package io.kslive.myness

import android.app.Application
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Base64
import androidx.compose.runtime.*
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

data class Pairing(val endpoint: Endpoint, val code: String, val finish: (Boolean) -> Unit)
data class WindowList(val mac: String, val title: String, val rows: List<Window>)
data class Closing(val mac: String, val row: Window)

fun iconFrom(data: String): Bitmap? {
    if (data.length !in 24..400000) return null
    val bytes = runCatching { Base64.decode(data,Base64.DEFAULT) }.getOrNull() ?: return null
    val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes,0,bytes.size,o)
    if (o.outWidth !in 1..256 || o.outHeight !in 1..256) return null
    return BitmapFactory.decodeByteArray(bytes,0,bytes.size)
}

class MynessState(app: Application): AndroidViewModel(app) {
    internal val pointers=PointerRouter()
    val vault = Vault(app)
    private val main = Handler(Looper.getMainLooper())
    private val discovery = Discovery(app,::discovered)
    var endpoints by mutableStateOf<Map<String,Endpoint>>(emptyMap()); private set
    var peers by mutableStateOf(vault.peers()); private set
    var selected by mutableStateOf(vault.selected.ifEmpty { peers.firstOrNull()?.id ?: "" }); private set
    val libraries = mutableStateMapOf<String,Library>()
    val errors = mutableStateMapOf<String,String>()
    val icons = mutableStateMapOf<Pair<String,String>, Bitmap>()
    private val links = mutableMapOf<String,Link>()
    private val active = mutableStateMapOf<String,Boolean>()
    private val retry = mutableMapOf<String,Long>()
    private val failures = mutableMapOf<String,Int>()
    private val contact = mutableMapOf<String,Long>()
    private val blocked = mutableSetOf<String>()
    private var foreground = false
    private var invitation=Invitation.bundled(app)?.takeUnless { vault.consumed(it.id) }
    private var enrollment:Job?=null
    var enrolling by mutableStateOf(invitation!=null && invitation?.expired==false); private set
    var enrollmentMessage by mutableStateOf("Подключаю твои Маки…"); private set
    private fun enroll() {
        val invite=invitation ?: return
        if(enrollment?.isActive==true || !foreground) return
        enrollment=viewModelScope.launch {
            var attempts=0
            while(foreground && invitation===invite) {
                if (vault.consumed(invite.id)) {
                    peers=vault.peers()
                    invitation=null
                    enrolling=false
                    if (peers.none { it.id==selected }) select(peers.first().id)
                    peers.forEach { p -> vault.address(p.id)?.let(discovery::remember) }
                    discovery.refresh()
                    peers.forEach { p -> endpoints[p.id]?.let { if (p.id !in links && p.id !in blocked) connect(it,p.key,false) } }
                    return@launch
                }
                if (invite.expired) {
                    invitation=null
                    enrolling=false
                    if(peers.isEmpty()) message="Приглашение истекло. Для автоподключения нужно новое."
                    return@launch
                }
                enrolling=true
                val local=invite.reachable(getApplication())
                if (local) {
                    try {
                        val installed=withContext(Dispatchers.IO) { invite.claim(vault) }
                        if(installed) continue
                        enrollmentMessage="Сохраняю доступ к Макам…"
                        attempts=0
                    } catch (e:CancellationException) { throw e }
                    catch (_:Exception) {
                        attempts++
                        if (attempts>1) enrollmentMessage="Жду MacBook в той же сети Wi-Fi…"
                    }
                } else enrollmentMessage="Подключись к Wi-Fi, к которому подключён MacBook."
                delay(if (attempts>3) 4500L else 1150L)
            }
        }
    }
    fun skipInvitation() {
        invitation=null
        enrolling=false
        enrollment?.cancel()
    }
    private var question: CountDownLatch? = null
    private var pairId = ""
    var pairing by mutableStateOf<Pairing?>(null); private set
    var connecting by mutableStateOf<String?>(null); private set
    var networkError by mutableStateOf<String?>(null); private set
    var pairingError by mutableStateOf<String?>(null)
    var message by mutableStateOf<String?>(null)
    var picker by mutableStateOf<WindowList?>(null)
    var closing by mutableStateOf<Closing?>(null)
    var opening by mutableStateOf<String?>(null)
    var rename by mutableStateOf<Peer?>(null)
    var settings by mutableStateOf(false)
    var add by mutableStateOf(false)
    var importAddress by mutableStateOf(false)
    fun importMac(text:String):String? = discovery.importCode(text)
    init {
        peers.forEach { peer -> vault.address(peer.id)?.let(discovery::remember) }
    }
    var searching by mutableStateOf(false)
    var query by mutableStateOf("")
    var tab by mutableIntStateOf(0)
    var listMode by mutableStateOf(false)
    var favs by mutableStateOf(vault.list("fav.$selected")); private set
    var recent by mutableStateOf(vault.list("recent.$selected")); private set
    var targets by mutableStateOf<List<Target>>(emptyList()); private set
    var choosing by mutableStateOf(false)
    var quitting by mutableStateOf<Quitting?>(null)
    val available get() = endpoints.values.filter { e -> peers.none { it.id == e.id } }
    val current get() = libraries[selected]
    fun connected(mac: String) = active[mac] == true
    fun name(id: String) = peers.find { it.id == id }?.label ?: endpoints[id]?.label ?: "Mac"
    fun icon(mac: String, app: MacApp?) = app?.let { icons[mac to it.icon] }
    private var openTicket = 0
    private val beat = object: Runnable {
        override fun run() {
            if (!foreground) return
            val now = SystemClock.elapsedRealtime()
            for (p in peers) {
                val id = p.id
                val endpoint = endpoints[id]
                if (connected(id)) {
                    if (now - (contact[id] ?: now) > 16000) {
                        drop(id)
                        errors[id] = "Мак не отвечает"
                    } else if (targets.isEmpty() || choosing || id == selected)
                        links[id]?.send(command("status"))
                    else links[id]?.send(command("ping", "t" to now))
                } else if (id !in links && id !in blocked && endpoint != null &&
                    (retry[id] ?: 0L) <= now) connect(endpoint,p.key,false)
            }
            main.postDelayed(this,if (targets.isEmpty() || choosing) 4100 else 7000)
        }
    }

    fun resume() {
        if (foreground) return
        foreground = true
        enroll()
        discovery.start()
        main.post(beat)
    }
    fun pause() {
        foreground = false
        enrollment?.cancel()
        enrollment=null
        main.removeCallbacks(beat)
        discovery.stop()
        cancelPair()
        links.keys.toList().forEach { drop(it) }
        opening = null
        openTicket++
        endpoints = emptyMap()
    }
    override fun onCleared() {
        pause()
        main.removeCallbacksAndMessages(null)
    }
    private fun discovered(snapshot: Map<String,Endpoint>, error: String?) {
        val old = endpoints
        endpoints = snapshot
        networkError = error
        peers.forEach { p ->
            snapshot[p.id]?.let { endpoint ->
                if (old[p.id] != endpoint && !connected(p.id) && p.id !in links && p.id !in blocked)
                    connect(endpoint,p.key,false)
            }
        }
        if (peers.isEmpty() && snapshot.isNotEmpty()) searching = false
    }
    fun refresh() {
        retry.clear()
        discovery.refresh()
        links.toMap().forEach { (id,l) -> if (connected(id)) l.send(command("catalog")) }
        searching = true
        main.postDelayed({ searching=false },1700)
    }
    fun select(id: String) {
        if (selected == id) return
        selected = id
        query = ""
        opening = null
        openTicket++
        vault.selected = id
        favs = vault.list("fav.$id")
        recent = vault.list("recent.$id")
        tab = 0
        if (connected(id)) links[id]?.send(command("catalog"))
    }
    fun updatePeer(peer: Peer, label: String) {
        val value = label.trim().take(30).ifEmpty { defaultName(peer.id,peer.model) }
        peers = peers.map { if(it.id == peer.id) it.copy(label=value) else it }
        vault.save(peers)
    }
    fun forget(id: String) {
        targets = targets.filterNot { it.peerId == id }
        if (targets.isEmpty()) choosing = false
        drop(id)
        libraries.remove(id)
        errors.remove(id)
        icons.keys.filter { it.first == id }.forEach { icons.remove(it) }
        blocked.remove(id)
        peers = peers.filterNot { it.id == id }
        vault.save(peers)
        discovery.forget(id)
        vault.clearMac(id)
        if (selected == id) select(peers.firstOrNull()?.id.orEmpty())
    }
    fun toggleFav(id: String) {
        favs = if (id in favs) favs-id else favs+id
        vault.list("fav.$selected",favs)
    }
    fun pair(e: Endpoint) {
        if (connecting != null) return
        val known = peers.find { it.id == e.id }
        pairingError = null
        blocked.remove(e.id)
        drop(e.id)
        pairId = e.id
        connecting = e.label
        connect(e,known?.key.orEmpty(),true)
    }
    fun cancelPair() {
        pairing?.finish?.invoke(false)
        question?.countDown()
        question = null
        pairing = null
        if (pairId.isNotEmpty()) drop(pairId)
        connecting = null
        pairId = ""
    }
    fun retry(id: String) {
        val endpoint = endpoints[id]
        if (endpoint == null) { refresh(); return }
        if (id in blocked) { pair(endpoint); return }
        val p = peers.find { it.id == id } ?: return
        drop(id)
        connect(endpoint,p.key,false)
    }
    private fun drop(id: String) {
        links.remove(id)?.close()
        active.remove(id)
        contact.remove(id)
    }
    private fun connect(e: Endpoint, key: String, manual: Boolean) {
        if (!foreground || e.id in links) return
        val id = e.id
        errors.remove(id)
        lateinit var link: Link
        fun onMain(block: () -> Unit) { main.post { if (links[id] === link && foreground) block() } }
        link = Link(e,vault,key,confirm = { code ->
            if (!manual) false else {
                val latch = CountDownLatch(1)
                var accepted = false
                main.post {
                    if (!foreground || links[id] !== link || pairId != id) latch.countDown()
                    else {
                        question = latch
                        pairing = Pairing(e,code) {
                            if (pairId == id && question === latch) {
                                accepted = it
                                pairing = null
                                question = null
                                latch.countDown()
                            }
                        }
                    }
                }
                latch.await(92,TimeUnit.SECONDS) && accepted
            }
        }, ready = { verified, _ ->
            onMain {
                if (manual) {
                    if (peers.none { it.id == id }) {
                        peers = peers + Peer(id,e.label,e.model,verified)
                        vault.save(peers)
                    }
                    pairId=""
                    connecting=null
                    pairing=null
                    question=null
                    pairingError=null
                    add=false
                    settings=false
                    select(id)
                }
                vault.remember(e)
                discovery.remember(e)
                active[id]=true
                failures.remove(id)
                retry.remove(id)
                errors.remove(id)
                contact[id]=SystemClock.elapsedRealtime()
                link.send(command("catalog"))
            }
        }, receive = { packet ->
            if (packet.kind == Packet.META) {
                val o = packet.json()
                if (o.optString("op") == "icons") {
                    val data=o.getJSONArray("items")
                    val decoded=(0 until data.length().coerceAtMost(200)).mapNotNull { i ->
                        val icon=data.getJSONArray(i)
                        iconFrom(icon.getString(1))?.let { icon.getString(0) to it }
                    }
                    onMain { decoded.forEach { (k,b) -> icons[id to k]=b } }
                } else onMain {
                    contact[id]=SystemClock.elapsedRealtime()
                    try { process(id,o) } catch (_:Exception) {
                        drop(id)
                        errors[id]="Не удалось прочитать список окон"
                    }
                }
            }
        }, lost = { text ->
            onMain {
                drop(id)
                if (manual) {
                    question?.countDown()
                    question=null
                    pairing=null
                    pairId=""
                    connecting=null
                    pairingError=text
                }
                if (text.contains("сопряжение") || text.contains("отменено") ||
                    text.contains("изменился") || text.contains("несовместима")) blocked.add(id)
                errors[id] = text
                val n=(failures[id] ?: 0)+1
                failures[id]=n
                retry[id]=SystemClock.elapsedRealtime() + (1000L shl n.coerceAtMost(5))
                if (selected==id) { opening=null; openTicket++ }
            }
        })
        links[id]=link
        link.start()
    }
    private fun process(id: String,o: JSONObject) {
        when (o.optString("op")) {
            "catalog","status" -> {
                val next=(libraries[id] ?: Library()).update(o)
                libraries[id]=next
                if (o.getString("op")=="catalog") {
                    val keys=next.apps.sortedByDescending { it.active }.map { it.icon }
                        .filter { it.isNotBlank() && (id to it) !in icons }.distinct()
                    keys.chunked(160).take(5).forEach {
                        links[id]?.send(command("icons","keys" to JSONArray(it)))
                    }
                } else if (next.devices.any { it.app == EMULATOR } && next.apps.none { it.id == EMULATOR })
                    links[id]?.send(command("catalog"))
            }
            "windows" -> {
                val appId=o.getString("app")
                if (opening!=appId || id!=selected) return
                opening=null
                val list=o.windows().filter { it.selectable && it.app == appId }
                val name=appName(id,appId)
                when(list.size) {
                    0 -> message="У «$name» пока нет доступных окон"
                    1 -> openWindow(id,list.first())
                    else -> picker=WindowList(id,name,list)
                }
            }
            "dismissed","quit_requested" -> {
                if (o.optString("op") == "dismissed") {
                    targets=targets.filterNot { target ->
                        target.peerId == id && target.window?.let { w ->
                            w.app == o.optString("app") && w.pid == o.optInt("pid") &&
                                (o.optBoolean("quit") || w.id == o.optLong("id"))
                        } == true
                    }
                    if (targets.isEmpty()) choosing=false
                }
                links[id]?.send(command("status"))
            }
            "hello" -> links[id]?.send(command("catalog"))
            "fail","notice" -> {
                if (selected == id) { message=o.optString("message").take(360); opening=null }
            }
            "end" -> drop(id)
        }
    }
    private fun appName(id: String,app: String)=libraries[id]?.apps?.find { it.id==app }?.name ?: app
    fun request(control: Boolean) { links[selected]?.send(command("permission","control" to control)) }
    fun openApp(a: MacApp) {
        val list=current?.windowsOf(a.id).orEmpty()
        if (list.size==1) return openWindow(selected,list.first())
        if (list.size>1) { picker=WindowList(selected,a.name,list); return }
        if (a.id == EMULATOR) { message="Запусти Android Emulator на Маке"; return }
        if (opening != null) return
        opening=a.id
        val ticket=++openTicket
        links[selected]?.send(command("launch","app" to a.id))
        main.postDelayed({ if(ticket==openTicket && opening==a.id) {
            opening=null
            message="Окно ещё не появилось. Проверь приложение на Маке."
        } },16000)
    }
    fun quitApplication(item: Quitting) {
        quitting=null
        if (!connected(item.mac) || !mayQuit(item.app.id)) { message="Приложение недоступно"; return }
        val command = item.row?.let {
            if (it.app != item.app.id) return
            dismiss(it,true)
        } ?: command("quit_app","app" to item.app.id)
        links[item.mac]?.send(command)
    }
    fun closeWindow(item: Closing) {
        if (connected(item.mac)) links[item.mac]?.send(dismiss(item.row))
        picker=null
        closing=null
    }
    fun openWindow(mac: String,window: Window?) {
        if (!connected(mac)) { message="Нет связи с ${name(mac)}"; return }
        if (libraries[mac]?.access?.capture != true) {
            message="Разреши запись экрана для Myness Bridge на ${name(mac)}"
            return
        }
        val name = when {
            window == null -> "Рабочий стол"
            window.device -> window.displayTitle
            else -> appName(mac,window.app)
        }
        if (window!=null) {
            val key="recent.$mac"
            val next=(listOf(window.app)+vault.list(key)).distinct().take(35)
            vault.list(key,next)
            if(mac==selected) recent=next
        }
        val t=Target(mac,window,name)
        if (choosing && targets.any { it.peerId==t.peerId && it.window?.id==t.window?.id && it.window?.pid==t.window?.pid }) {
            message="Это окно уже открыто. Выбери другое."
            picker=null
            return
        }
        targets=if(choosing) (targets+t).take(3)
            else listOf(t)
        choosing=false
        opening=null
        picker=null
    }
    fun remove(t: Target) {
        targets=targets-t
        choosing=false
        if (targets.isEmpty()) links[selected]?.send(command("status"))
    }
}
