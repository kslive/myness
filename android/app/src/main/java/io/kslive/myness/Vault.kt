package io.kslive.myness

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.json.JSONArray
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** The installation identity never leaves app-private storage in clear text.
 * Service IDs are discovery hints. Trust always uses the full remote key.
 */
class Vault(context: Context) {
    private val prefs = context.getSharedPreferences("myness.local.v1", Context.MODE_PRIVATE)
    private val alias = "myness.identity.wrapper.v1"
    private fun wrappingKey(create: Boolean): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        check(create) { "Ключ Android недоступен" }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(KeyGenParameterSpec.Builder(alias,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
        return generator.generateKey()
    }
    fun identity(generate: () -> ByteArray): ByteArray = synchronized(identityLock) {
        val encoded = prefs.getString("identity", null)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        if (encoded == null) {
            cipher.init(Cipher.ENCRYPT_MODE, wrappingKey(true))
            val raw = generate()
            try {
                check(cipher.iv.size == 12 && raw.size == 96)
                val blob = cipher.iv + cipher.doFinal(raw)
                check(prefs.edit().putString("identity", Base64.encodeToString(blob, Base64.NO_WRAP)).commit())
                raw
            } catch (e: Exception) { raw.fill(0); throw e }
        } else {
            val blob = Base64.decode(encoded, Base64.NO_WRAP)
            check(blob.size == 124)
            cipher.init(Cipher.DECRYPT_MODE, wrappingKey(false), GCMParameterSpec(128, blob, 0, 12))
            cipher.doFinal(blob, 12, blob.size - 12)
        }
    }
    fun peers() = JSONArray(prefs.getString("peers", "[]")!!).objects().map {
        Peer(it.getString("id"), it.getString("label"), it.getString("model"), it.getString("key"))
    }
    private fun encode(peers: List<Peer>): String {
        val list = JSONArray()
        peers.forEach { list.put(json("id" to it.id,"label" to it.label,"model" to it.model,"key" to it.key)) }
        return list.toString()
    }
    @Synchronized fun save(peers: List<Peer>) { prefs.edit().putString("peers",encode(peers)).apply() }
    internal fun consumed(id:String) = prefs.getString("joined",null)==id
    @Synchronized internal fun install(id:String,payload:org.json.JSONObject,count:Int) {
        if (consumed(id)) return
        val merged=mergeInvitation(peers(),payload,count)
        val editor=prefs.edit().putString("peers",encode(merged)).putString("joined",id)
        for (mac in payload.getJSONArray("macs").objects()) {
            val pin=publicId(mac.getString("key"))
            parseBridgeCode(mac.optString("hint"))?.singleOrNull()?.takeIf { it.id==pin }?.let {
                editor.putString("address.$pin",it.bridgeCode())
            }
        }
        check(editor.commit())
    }
    var selected: String
        get() = prefs.getString("selected", "")!!
        set(value) { prefs.edit().putString("selected",value).apply() }
    var quality: Int
        get() = prefs.getInt("quality",0).coerceIn(0,3)
        set(value) { prefs.edit().putInt("quality",value).apply() }
    fun list(key: String) = JSONArray(prefs.getString(key, "[]")!!).strings()
    fun list(key: String, items: List<String>) { prefs.edit().putString(key,JSONArray(items).toString()).apply() }
    fun remember(endpoint: Endpoint) {
        prefs.edit().putString("address.${endpoint.id}",endpoint.bridgeCode()).apply()
    }
    fun address(id: String): Endpoint? = parseBridgeCode(prefs.getString("address.$id",null) ?: "")?.singleOrNull()?.takeIf { it.id == id }
    fun clearMac(id: String) { prefs.edit().remove("address.$id").remove("fav.$id").remove("recent.$id").apply() }
    companion object { private val identityLock = Any() }
}
