package io.kslive.myness

import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.SystemClock
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Test
import org.junit.Assume.assumeTrue
import java.net.*
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** Instrumentation-only adapter. Bind only the isolated emulator Wi-Fi interface
 * and forward only this QA tablet's connections to the synthetic loopback fixture. */
class LanPeer {
    @Test fun advertiseFixture() {
        val args = InstrumentationRegistry.getArguments()
        val pin = args.getString("fixture").orEmpty()
        val client = args.getString("tablet").orEmpty()
        assumeTrue(Build.FINGERPRINT.contains("generic") || Build.HARDWARE.contains("ranchu"))
        assumeTrue(pin.matches(Regex("[0-9a-f]{20}")) && client.matches(Regex("10[.]0[.]2[.][0-9]{1,3}")))
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val wallet = context.cacheDir
        val nsd = context.getSystemService(NsdManager::class.java)
        val wifi = NetworkInterface.getByName("wlan0").inetAddresses.toList()
            .filterIsInstance<Inet4Address>().first { it.hostAddress!!.startsWith("10.0.2.") }
        val started = CountDownLatch(1)
        val registration = object : NsdManager.RegistrationListener {
            override fun onRegistrationFailed(s:NsdServiceInfo,e:Int) {}
            override fun onServiceRegistered(s:NsdServiceInfo) { if (s.serviceName == "$pin-book") started.countDown() }
            override fun onServiceUnregistered(s:NsdServiceInfo) {}
            override fun onUnregistrationFailed(s:NsdServiceInfo,e:Int) {}
        }
        ServerSocket(0,8,wifi).use { server ->
            val info = NsdServiceInfo().apply {
                serviceName = "$pin-book"
                serviceType = "_myness._tcp."
                port = server.localPort
            }
            server.soTimeout = 800
            nsd.registerService(info,NsdManager.PROTOCOL_DNS_SD,registration)
            try {
                assertTrue(started.await(20,TimeUnit.SECONDS))
                wallet.resolve("qa-advertising").writeText("registered")
                val end = SystemClock.elapsedRealtime()+3_600_000L
                while (SystemClock.elapsedRealtime()<end && !wallet.resolve("qa-lan-stop").exists()) {
                    val incoming = try { server.accept() } catch (_:SocketTimeoutException) { continue }
                    if (incoming.inetAddress.hostAddress!=client) { incoming.close(); continue }
                    thread(isDaemon=true) {
                        runCatching {
                            incoming.use { tablet ->
                                Socket("127.0.0.1",37733).use { mac ->
                                    tablet.tcpNoDelay=true;mac.tcpNoDelay=true
                                    thread(isDaemon=true) {
                                        runCatching { mac.getInputStream().copyTo(tablet.getOutputStream(),65536) }
                                        runCatching { tablet.close() }
                                    }
                                    tablet.getInputStream().copyTo(mac.getOutputStream(),65536)
                                }
                            }
                        }
                    }
                }
            } finally {
                wallet.resolve("qa-advertising").delete()
                nsd.unregisterService(registration)
            }
        }
    }
}
