package io.kslive.myness

import android.content.Context
import android.net.ConnectivityManager
import org.json.JSONObject
import java.net.Inet4Address
import java.net.InetAddress
import java.security.MessageDigest

internal fun publicId(key:String):String {
    require(key.matches(Regex("[0-9a-f]{64}")) && key.any {it!='0'})
    return MessageDigest.getInstance("SHA-256").digest(key.toByteArray()).take(10)
        .joinToString("") { "%02x".format(it.toInt() and 255) }
}
internal fun mergeInvitation(existing:List<Peer>, payload:JSONObject, count:Int):List<Peer> {
    require(payload.getString("op")=="installed" && payload.getInt("version")==1)
    val rows=payload.getJSONArray("macs")
    require(rows.length()==count && count in 1..12)
    val imported=rows.objects().map { row ->
        val key=row.getString("key")
        val id=publicId(key)
        val model=row.getString("model")
        val name=row.getString("label")
        require(parseService("$id-$model")!=null && name.isNotBlank() && name.length<=72 &&
            name.none { it.isISOControl() || it in '\u202A'..'\u202E' || it in '\u2066'..'\u2069' })
        require(existing.none { it.id==id && it.key!=key })
        Peer(id,name,model,key)
    }
    require(imported.distinctBy { it.id }.size==count)
    return (existing+imported).distinctBy { it.id }
}

/**
 * Optional one-device bootstrap. Only a personal, privately sideloaded build
 * carries a short-lived invitation. There is no Bridge or tablet private key
 * in that file. Regular releases don't contact an invitation endpoint.
 */
internal class Invitation private constructor(val host:String,val port:Int,val server:String,
    private val ticket:String,val expires:Long,val count:Int) {
    val id=publicId(server)
    val expired get()=System.currentTimeMillis()/1000>=expires
    fun reachable(context:Context):Boolean {
        val dst=InetAddress.getByName(host) as? Inet4Address ?: return false
        return context.getSystemService(ConnectivityManager::class.java).localLinks().any { it.contains(dst) }
    }
    // Returns false while the owner is provisioning the approved Mac list.
    fun claim(vault:Vault):Boolean {
        check(!expired)
        val native=NativeLink { false }
        val raw=vault.identity { native.generate() }
        val handle=native.create()
        try {
            val owner=publicId(String(raw,32,64,Charsets.US_ASCII))
            // A Bonjour response, matching IP, or changed key cannot request a ticket.
            check(native.connect(handle,raw,host,port,id,server)==server && !expired)
            val proof=command("myness-invite-v1","ticket" to ticket).toString().toByteArray()
            try { native.write(handle,Packet.META,proof) } finally { proof.fill(0) }
            val response=native.read(handle)
            check(response.kind==Packet.META && response.bytes.size<=8192 && !expired)
            val body=response.json()
            if (body.getString("op")=="pending") return false
            vault.install(id,body,count)
            // Closing the invitation on the Mac is best effort after durable save.
            runCatching { native.write(handle,Packet.META,command("saved","ticket" to owner).toString().toByteArray()) }
            return true
        } finally { raw.fill(0); native.close(handle) }
    }

    companion object {
        internal fun parse(text:String):Invitation {
            require(text.length in 1..1024)
            val data=JSONObject(text)
            require(data.getInt("version")==1)
            val server=data.getString("server")
            val host=data.getString("host")
            val port=data.getInt("port")
            val proof=data.getString("ticket")
            val count=data.getInt("count")
            val expiry=data.getLong("expires")
            require(proof.matches(Regex("[0-9a-f]{64}")) && proof!=server && count in 1..12)
            val parsed=parseBridgeCode(publicId(server)+"-mac@"+host+":"+port)?.singleOrNull()
            require(parsed!=null && parsed.host==host && parsed.port==port)
            return Invitation(host,port,server,proof,expiry,count)
        }
        fun bundled(context:Context):Invitation? = runCatching {
            context.assets.open("myness-join-v1.json").bufferedReader().use { parse(it.readText()) }
        }.getOrNull()
    }
}
