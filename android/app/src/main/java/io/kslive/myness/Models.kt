package io.kslive.myness

import org.json.JSONArray
import org.json.JSONObject

const val SIM = "com.apple.iphonesimulator"
const val EMULATOR = "org.android.emulator.window"
const val PROTOCOL = 2
data class Endpoint(val id: String, val model: String, val host: String, val port: Int) {
    val label: String get() = defaultName(id, model)
}
fun defaultName(id: String, model: String): String {
    val prefix = when (model) {
        "book" -> "MacBook"
        "imac" -> "iMac"
        "mini" -> "Mac mini"
        "studio" -> "Mac Studio"
        else -> "Mac"
    }
    return "$prefix · ${id.take(4).uppercase()}"
}

data class Peer(val id: String, val label: String, val model: String, val key: String)
data class MacApp(val id: String, val name: String, val category: Int, val active: Boolean, val icon: String) {
    val simulator get() = id == SIM || id == EMULATOR
}

data class Window(
    val app: String, val pid: Int, val id: Long, val title: String, val width: Int,
    val height: Int, val visible: Boolean
) {
    val device get() = app == SIM || app == EMULATOR
    val isDesktop get() = id == 0L
    val dimensions get() = "$width × $height"
    val displayTitle get() = title.removePrefix("Android Emulator - ").ifBlank { "Окно $id" }
    val selectable get() = id > 0 && pid > 0 && (!device || visible ||
        (app == EMULATOR && title.startsWith("Android Emulator - ") && title.removePrefix("Android Emulator - ").isNotBlank()))
    fun same(other: Window) = id == other.id && app == other.app && pid == other.pid
    companion object {
        fun parse(o: JSONObject) = Window(o.getString("app"), o.getInt("pid"), o.getLong("id"),
            o.optString("title").take(500), o.optDouble("w", 0.0).toInt(),
            o.optDouble("h", 0.0).toInt(), o.optBoolean("visible"))
    }
}
data class Access(val capture: Boolean, val control: Boolean)
data class Library(val apps: List<MacApp> = emptyList(), val windows: List<Window> = emptyList(),
                   val access: Access = Access(false, false)) {
    val devices get() = windows.filter { it.device && it.selectable }
    fun windowsOf(app: String) = windows.filter { it.app == app && it.selectable }
    fun update(o: JSONObject): Library {
        val access = o.getJSONObject("access").let { Access(it.optBoolean("capture"), it.optBoolean("control")) }
        val list = if (o.getString("op") == "catalog") {
            o.getJSONArray("apps").objects().map {
                MacApp(it.getString("id"), it.getString("name").take(128), it.optInt("category"),
                    it.optBoolean("active"), it.optString("icon_key"))
            }.distinctBy { it.id }.sortedBy { it.name.lowercase() }
        } else {
            val ids = o.getJSONArray("ids").strings().toHashSet()
            apps.map { it.copy(active = it.id in ids) }
        }
        return Library(list, o.windows(), access)
    }
}
fun JSONObject.windows() = getJSONArray("windows").objects().map { Window.parse(it) }
fun JSONArray.objects(): List<JSONObject> = List(length().coerceAtMost(5000)) { getJSONObject(it) }
fun JSONArray.strings(): List<String> = List(length().coerceAtMost(5000)) { getString(it) }
fun json(vararg entries: Pair<String, Any>): JSONObject = JSONObject().apply {
    for ((k,v) in entries) put(k,v)
}
fun command(op: String, vararg entries: Pair<String, Any>) = json("op" to op, *entries)
fun watch(w: Window?, quality: Int) = if (w == null) command("desktop", "quality" to quality)
    else command("watch", "app" to w.app, "id" to w.id, "pid" to w.pid, "quality" to quality)
fun dismiss(w: Window, quit: Boolean = false) = command("dismiss", "app" to w.app, "id" to w.id, "pid" to w.pid, "quit" to quit)
private val protectedApps = setOf("com.apple.finder","com.apple.dock","com.apple.loginwindow","com.apple.WindowManager",
    "com.apple.systemuiserver","com.apple.accessibility.universalAccessAuthWarn","com.apple.SecurityAgent")
fun mayQuit(id: String) = id.isNotBlank() && id !in protectedApps && id != EMULATOR && !id.startsWith("local.myness.")
data class Quitting(val mac:String,val app:MacApp,val row:Window?=null)
data class Target(val peerId: String, val window: Window?, val name: String)

fun parseService(name: String): Pair<String, String>? {
    val match = Regex("([0-9a-fA-F]{20})-(book|imac|mini|mac|studio)").matchEntire(name) ?: return null
    return match.groupValues[1].lowercase() to match.groupValues[2]
}

// Use the resolved address only when directly reachable through a local IPv4 link.
fun onLink(address: ByteArray, local: ByteArray, prefix: Int): Boolean {
    if (address.size != 4 || local.size != 4 || prefix !in 1..32 || address.contentEquals(local)) return false
    val first = address[0].toInt() and 255
    if (first == 0 || first == 127 || first >= 224) return false
    for (i in 0..3) {
        val mask = (255 shl (8 - (prefix - i * 8).coerceIn(0,8))) and 255
        if ((address[i].toInt() xor local[i].toInt()) and mask != 0) return false
    }
    return true
}
