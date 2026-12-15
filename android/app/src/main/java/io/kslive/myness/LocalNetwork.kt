package io.kslive.myness

import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.SystemClock
import java.net.DatagramPacket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.MulticastSocket
import java.net.SocketTimeoutException
import java.security.SecureRandom
import kotlin.concurrent.thread

internal data class LocalLink(val network: Network, val address: Inet4Address, val prefix: Int) {
    fun contains(candidate: Inet4Address): Boolean = (candidate.isSiteLocalAddress || candidate.isLinkLocalAddress) &&
        onLink(candidate.address,address.address,prefix)
}

@Suppress("DEPRECATION")
internal fun ConnectivityManager.localLinks(): List<LocalLink> = runCatching {
    allNetworks.flatMap { network ->
        val caps = getNetworkCapabilities(network) ?: return@flatMap emptyList()
        if (!caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
            !caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)) return@flatMap emptyList()
        if (caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) return@flatMap emptyList()
        getLinkProperties(network)?.linkAddresses.orEmpty().mapNotNull { item ->
            val addr = item.address as? Inet4Address ?: return@mapNotNull null
            if (addr.isSiteLocalAddress || addr.isLinkLocalAddress) LocalLink(network,addr,item.prefixLength) else null
        }
    }
}.getOrDefault(emptyList())

/** Legacy unicast replies to one multicast PTR question. Only used when NSD
 * cannot populate the list, on a permitted, directly attached LAN. */
internal class LocalQuery(private val accept: (List<Endpoint>) -> Unit) {
    private val sockets = mutableSetOf<MulticastSocket>()
    @Volatile private var closed = false
    fun start(links: List<LocalLink>) {
        links.distinctBy { it.network }.take(3).forEach { link ->
            thread(name="Myness Bonjour", isDaemon=true) {
                try { query(link) } catch (_:Exception) { /* NSD is still the primary listener */ }
            }
        }
    }
    fun close() {
        closed = true
        synchronized(sockets) { sockets.forEach { it.close() }; sockets.clear() }
    }
    @Suppress("DEPRECATION")
    private fun query(link: LocalLink) {
        MulticastSocket(null).use { socket ->
            synchronized(sockets) {
                if (closed) return
                sockets += socket
            }
            try {
                link.network.bindSocket(socket)
                socket.bind(InetSocketAddress(link.address,0))
                socket.networkInterface = java.net.NetworkInterface.getByInetAddress(link.address) ?: return
                socket.timeToLive=255
                val id=SecureRandom().nextInt(65535)+1
                val request=Bonjour.request(id)
                val target=InetAddress.getByAddress(byteArrayOf(224.toByte(),0,0,251.toByte()))
                val end=SystemClock.elapsedRealtime()+2350
                val packet=DatagramPacket(ByteArray(9000),9000)
                socket.send(DatagramPacket(request, request.size, target,5353))
                repeat(96) {
                    if (closed) return
                    val remaining=end-SystemClock.elapsedRealtime()
                    if (remaining<=0) return
                    socket.soTimeout=remaining.toInt()
                    packet.length=packet.data.size
                    try { socket.receive(packet) } catch (_: SocketTimeoutException) { return }
                    val src=packet.address as? Inet4Address ?: return@repeat
                    if (packet.port != 5353 || !link.contains(src)) return@repeat
                    val endpoints=Bonjour.endpoints(packet.data.copyOf(packet.length),id,src)
                    if (endpoints.isNotEmpty() && !closed) accept(endpoints)
                }
            } finally { synchronized(sockets) { sockets -= socket } }
        }
    }
}
