package io.kslive.myness

import java.net.Inet4Address
import java.net.InetAddress
import java.util.Locale

/** Resolve the one DNS-SD type used by Bridge. No scanning or probing other ports.
 * Each legacy unicast reply must carry its own matching PTR, SRV and A records.
 * Discovery is never authentication. The encrypted session verifies the advertised ID.
 */
internal object Bonjour {
    private const val SERVICE = "_myness._tcp.local"
    fun request(nonce: Int) = byteArrayOf(
        (nonce ushr 8).toByte(), nonce.toByte(), 0,0, 0,1, 0,0, 0,0, 0,0
    ) + "\u0007_myness\u0004_tcp\u0005local\u0000\u0000\u000c\u0000\u0001".toByteArray()

    private class Packet(val bytes:ByteArray) {
        var pos = 0
        fun byte() = bytes[pos++].toInt() and 255
        fun word() = (byte() shl 8) or byte()
        fun name(): String {
            val labels = mutableListOf<String>()
            var back = -1
            var length = 0
            repeat(64) {
                val at = pos
                val size = byte()
                when {
                    size == 0 -> {
                        if (back >= 0) pos = back
                        return labels.joinToString(".").lowercase(Locale.ROOT)
                    }
                    size and 192 == 192 -> {
                        val target = ((size and 63) shl 8) or byte()
                        require(target in 12 until at)
                        if (back < 0) back = pos
                        pos = target
                    }
                    else -> {
                        require(size in 1..63 && pos+size<=bytes.size)
                        length+=size+1
                        require(length <= 255)
                        val part = String(bytes,pos,size,Charsets.UTF_8)
                        require('.' !in part && part.none { it.isISOControl() })
                        labels.add(part)
                        pos+=size
                    }
                }
            }
            error("Bad DNS compression")
        }
    }

    fun endpoints(bytes:ByteArray, nonce:Int, source:Inet4Address):List<Endpoint> = runCatching {
        require(bytes.size in 12..9000)
        val input = Packet(bytes)
        require(input.word() == nonce && input.word() and 0xfa0f == 0x8000)
        val questions = input.word()
        val records = input.word()+input.word()+input.word()
        require(questions in 0..8 && records in 1..96)
        repeat(questions) { input.name(); input.word(); input.word() }
        val servers = mutableMapOf<String,Pair<String,Int>>()
        val types = mutableSetOf<String>()
        val matches = mutableSetOf<String>()
        repeat(records) {
            val key = input.name()
            val type = input.word()
            val klass = input.word() and 0x7fff
            val lifetime = input.word() or input.word()
            val length = input.word()
            val end = input.pos + length
            require(end<=bytes.size)
            if (lifetime != 0 && klass == 1) when (type) {
                12 -> if (key == SERVICE) types.add(input.name())
                33 -> if (key.endsWith(".$SERVICE") && length>=7) {
                    input.word(); input.word()
                    val port = input.word()
                    val host = input.name()
                    if (port>=1024 && host.endsWith(".local")) servers[key] = host to port
                }
                1 -> if (length==4 && source.address.contentEquals(bytes.copyOfRange(input.pos,end))) matches.add(key)
            }
            require(input.pos<=end)
            input.pos = end
        }
        types.mapNotNull { name ->
            val (host,port) = servers[name] ?: return@mapNotNull null
            if (host !in matches) return@mapNotNull null
            val (id,model) = parseService(name.removeSuffix(".$SERVICE")) ?: return@mapNotNull null
            Endpoint(id,model,source.hostAddress!!,port)
        }
    }.getOrDefault(emptyList())
}

/** A host may also share its public discovery hint for networks filtering multicast.
 * There is no private key, credential or auto-pair token in this string. */
internal fun parseBridgeCode(raw:String):List<Endpoint>? {
    if (raw.length !in 1..3000) return null
    val values = raw.trim().split(Regex("[,;\\s]+"))
    if (values.size !in 1..24) return null
    return values.map { entry ->
        val item = entry.removePrefix("myness://")
        val (id,model) = parseService(item.substringBefore('@')) ?: return null
        val host = item.substringAfter('@',"").substringBefore(':')
        val bytes = host.split('.').map { b ->
            if (b.length !in 1..3 || b.any { it !in '0'..'9' }) return null
            val n = b.toInt()
            if(n !in 0..255 || b != n.toString()) return null
            n.toByte()
        }
        if (bytes.size!=4) return null
        val ip=InetAddress.getByAddress(bytes.toByteArray())
        if (!ip.isSiteLocalAddress && !ip.isLinkLocalAddress) return null
        val port = item.substringAfter('@').substringAfter(':',"").toIntOrNull() ?: return null
        if(port !in 1024..65535) return null
        Endpoint(id,model,host,port)
    }.distinctBy { it.id }
}
internal fun Endpoint.bridgeCode() = "$id-$model@$host:$port"
