package io.kslive.myness

import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Test
import org.junit.Assume.assumeTrue
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

class LinkTest {
    @Test fun encryptedRoundtrip() {
        val pin = InstrumentationRegistry.getArguments().getString("fixture").orEmpty()
        assumeTrue(pin.length == 20)
        val vault = Vault(InstrumentationRegistry.getInstrumentation().targetContext)
        val codes = mutableListOf<String>()
        val link = NativeLink { codes.add(it); true }
        val identity = vault.identity { link.generate() }
        val repeat = Vault(InstrumentationRegistry.getInstrumentation().targetContext).identity { link.generate() }
        assertTrue(repeat.contentEquals(identity))
        repeat.fill(0)
        val handle = link.create()
        val key = try {
            val value = link.connect(handle,identity,"127.0.0.1",37733,pin,"")
            assertEquals(64,value.length)
            assertTrue(codes.single().matches(Regex("[0-9A-F]{4}  [0-9A-F]{4}  [0-9A-F]{4}")))
            assertEquals(2,link.read(handle).json().getInt("v"))
            link.write(handle,0,command("catalog").toString().toByteArray())
            val catalog = Library().update(link.read(handle).json())
            assertTrue(catalog.apps.isNotEmpty())
            assertEquals(3,catalog.devices.size)
            link.write(handle,0,command("ping","t" to 773).toString().toByteArray())
            assertEquals(773,link.read(handle).json().getInt("t"))
            value
        } finally { link.close(handle) }
        val second = link.create()
        val done = CountDownLatch(1)
        try {
            assertEquals(key,link.connect(second,identity,"127.0.0.1",37733,pin,key))
            assertEquals(1,codes.size)
            assertEquals("hello",link.read(second).json().getString("op"))
            thread(isDaemon=true) {
                try { link.read(second) } catch (_: IOException) { done.countDown() }
            }
        } finally { link.close(second) }
        assertTrue(done.await(3,TimeUnit.SECONDS))
        val wrong = link.create()
        try {
            try { link.connect(wrong,identity,"127.0.0.1",37733,pin,"0".repeat(64)); fail("accepted different key") }
            catch (e: IOException) { assertTrue(e.message!!.contains("Ключ")) }
        } finally { link.close(wrong) }
        val denied = NativeLink { false }
        val h = denied.create()
        try {
            try { denied.connect(h,identity,"127.0.0.1",37733,pin,""); fail("accepted rejected pairing") }
            catch (e: IOException) { assertTrue(e.message!!.contains("отменено")) }
        } finally { denied.close(h); identity.fill(0) }
    }
}
