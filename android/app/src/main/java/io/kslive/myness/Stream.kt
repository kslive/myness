package io.kslive.myness

import android.app.Application
import android.net.wifi.WifiManager
import android.os.Build
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.Surface
import androidx.compose.runtime.*
import org.json.JSONObject
import java.io.Closeable

/** A pane owns a pinned, independently cancellable viewer connection. The library
 * can be rediscovered without interrupting an already authenticated video stream.
 */
class Stream(val vm: MynessState, val target: Target) : Closeable {
    private val main = Handler(Looper.getMainLooper())
    private var endpoint: Endpoint? = null
    private var surface: Surface? = null
    private var foreground = false
    private var disposed = false
    private var attempt = 0
    private var session: Session? = null
    private val adaptive = Adaptive(vm.vault.quality)
    var quality by mutableIntStateOf(adaptive.preference); private set
    var error by mutableStateOf<String?>(null); private set
    var info by mutableStateOf<VideoInfo?>(null); private set
    var ready by mutableStateOf(false); private set
    var control by mutableStateOf(false); private set
    var audio by mutableStateOf(false); private set
    var audioPending by mutableStateOf(false); private set
    var fps by mutableIntStateOf(0); private set
    var sourceFps by mutableIntStateOf(0); private set
    var displayDelay by mutableLongStateOf(-1L); private set
    var hardwareDecoder by mutableStateOf<Boolean?>(null); private set
    internal val meter:FrameMeter? get()=session?.meter
    var ping by mutableLongStateOf(-1); private set
    var rate by mutableFloatStateOf(0f); private set
    var zoom by mutableFloatStateOf(1f)
    var canFind by mutableStateOf(false); private set
    var simulatorGestures by mutableStateOf(target.window?.app == SIM)
    var viewport: RemoteView? = null
    val transfer = Transfer(vm.getApplication<Application>(), ::message)
    fun message(text: String) { if (!disposed) vm.message = text.take(250) }
    fun find(e: Endpoint?) {
        endpoint = e
        canFind = e != null
        if (session == null && e != null && error == null) start()
    }
    fun resume() { foreground = true; start() }
    fun pause() {
        foreground = false
        main.removeCallbacksAndMessages(null)
        error = null
        halt()
    }
    fun attach(s: Surface?) {
        if (s === surface) return
        halt()
        surface = s
        start()
    }
    fun reconnect() {
        attempt = 0
        error = null
        halt()
        if (endpoint == null) vm.refresh()
        start()
    }
    private fun start() {
        if (disposed || !foreground || session != null || error != null) return
        val s = surface?.takeIf { it.isValid } ?: return
        val e = endpoint ?: return
        val peer = vm.peers.find { it.id == target.peerId } ?: return
        if (e.id != peer.id || peer.key.isBlank()) return
        val run = Session(s,e,peer.key,adaptive.value)
        session = run
        run.link.start()
        main.postDelayed(run,1600)
    }
    private fun halt() {
        val old = session
        viewport?.cancelInput()
        session = null
        old?.close()
        transfer.disconnect()
        ready = false; audio = false; audioPending = false; control = false
        info = null; fps = 0; ping = -1; rate = 0f
        sourceFps=0;displayDelay=-1;hardwareDecoder=null
    }
    override fun close() {
        disposed = true
        pause()
        transfer.close()
        surface = null
        viewport = null
    }
    fun send(cmd: JSONObject): Boolean = session?.link?.send(cmd) == true
    fun quality(next: Int) {
        quality = next
        send(command("quality","value" to adaptive.select(next)))
        if (error != null) reconnect()
    }
    fun toggleAudio() {
        if (ready && !audioPending) audioPending = send(command("audio","on" to !audio))
    }
    fun event(type: Int, point: Point = Point(.5,.5), code: Int = 0, flags: Int = 0,
              n: Int = 0, z: Int = 0, text: String = "", delay: Int = 0) {
        if (type != 7 && (!ready || !control)) return
        val body = json("event" to type,"x" to point.x.coerceIn(0.0,1.0),"y" to point.y.coerceIn(0.0,1.0),
            "flags" to flags,"code" to code,"n" to n,"z" to z,"text" to text)
        session?.link?.send(command("input","input" to body), type == 0, delay)
    }
    fun press(code: Int, flags: Int = 0, text: String = "") {
        event(4,code=code,flags=flags,text=text)
        event(5,code=code,flags=flags,text=text)
    }
    fun paste(text: String) {
        if (text.isEmpty()) return
        if (text.toByteArray().size > 1024*1024) { message("В буфере больше 1 МБ текста"); return }
        send(command("paste","data" to json("kind" to "text","value" to text)))
    }
    fun type(text: String) {
        // CJK and emoji are sent as Unicode, never as synthetic shortcuts.
        if (text.codePointCount(0,text.length) > 256 || text.any { it.isISOControl() }) {
            paste(text)
            return
        }
        var from=0
        while (from < text.length) {
            var end = (from+12).coerceAtMost(text.length)
            if (end < text.length && text[end-1].isHighSurrogate()) end--
            if (end <= from) return
            press(0,text=text.substring(from,end))
            from = end
        }
    }
    fun requestCopy() {
        val run = session ?: return
        if (!ready || !control || transfer.busy) return
        run.copyUntil = SystemClock.elapsedRealtime() + 10000
        send(command("copy","cut" to false))
    }
    fun upload(uri: Uri) {
        // The system picker may stop the Activity. Wait for fresh LAN resolution.
        val until = SystemClock.elapsedRealtime()+18000
        fun dispatch() {
            if (disposed) return
            val endpoint = this.endpoint
            val peer = vm.peers.find { it.id == target.peerId }
            if (foreground && endpoint != null && peer != null && peer.id == endpoint.id) {
                transfer.sendFile(uri,endpoint,peer,vm.vault)
            } else if (SystemClock.elapsedRealtime() > until) message("Проверь связь с Маком и выбери файл ещё раз")
            else main.postDelayed({dispatch()},350)
        }
        dispatch()
    }
    private inner class Session(s: Surface, e: Endpoint, key: String, startQuality: Int) : Runnable, Closeable {
        // Keep Wi-Fi out of power-save batching only during an active viewer.
        // This is a Wi-Fi lock, never a CPU wake lock or a screen-on request.
        private val wifi = if (Build.VERSION.SDK_INT>=29) runCatching {
            val manager=vm.getApplication<Application>().getSystemService(WifiManager::class.java)
            manager?.createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY,"Myness:Stream")
                ?.apply { setReferenceCounted(false); acquire() }
        }.getOrNull() else null
        private val started = SystemClock.elapsedRealtime()
        private var waitingSince = started
        private var last = started
        @Volatile private var contact = started
        @Volatile private var soundOn = false
        @Volatile var copyUntil = 0L
        private val bytes = java.util.concurrent.atomic.AtomicLong()
        private val received=java.util.concurrent.atomic.AtomicInteger()
        val meter=FrameMeter()
        private val sound = Sound()
        private var dimensions: VideoSize? = null
        // The last frame stays interactive until the new decoder produces output.
        // Never put the opaque connection screen over an adaptive quality change.
        private var incoming: VideoInfo? = null
        private var lastNotice: String? = null
        val link: Link = Link(e,vm.vault,key,{false}, { _, hello ->
            post {
                control = hello.optJSONObject("access")?.optBoolean("control") == true
                send(watch(target.window,startQuality))
            }
        },::receive,{reason->post{failure(reason,true)}})
        private val video = VideoWorker(s,
            { link.send(command("refresh")) },
            { size -> post {
                incoming?.takeIf { it.size==size }?.let {
                    info=it
                    incoming=null
                    ready=true
                    attempt=0
                }
            } },
            { stamp -> meter.displayed(stamp,System.nanoTime()) },
            { reason -> post { failure(reason,false) } })
        fun post(action: () -> Unit) { main.post { if (session === this) action() } }
        private fun failure(reason: String, retry: Boolean) {
            halt()
            if (retry && foreground && attempt < 2) {
                attempt++
                main.postDelayed({start()},950L*attempt)
            } else error = reason.take(250)
        }
        private fun receive(p: Packet) {
            contact = SystemClock.elapsedRealtime()
            bytes.addAndGet(p.bytes.size.toLong())
            when (p.kind) {
                Packet.KEY,Packet.FRAME -> dimensions?.let { received.incrementAndGet(); video.push(it,p) }
                Packet.AUDIO -> if (soundOn) try { sound.play(p.bytes) }
                    catch (_: Exception) {
                        soundOn = false
                        post { send(command("audio","on" to false)); message("Звук недоступен на этом устройстве") }
                    }
                Packet.FILE -> transfer.block(p.bytes)
                Packet.META -> {
                    val o = p.json()
                    when (o.getString("op")) {
                        "format" -> {
                            val description = VideoInfo.parse(o,target)
                            dimensions = description.size
                            post {
                                if (ready && info?.size==description.size) {
                                    info=description
                                    incoming=null
                                } else {
                                    if (incoming==null) waitingSince=SystemClock.elapsedRealtime()
                                    incoming=description
                                }
                            }
                        }
                        "audio" -> {
                            val on = o.getBoolean("on")
                            soundOn = on
                            if (!on) sound.mute()
                            post { audio = on; audioPending = false }
                        }
                        "clip","offer" -> if (copyUntil >= contact) {
                            copyUntil = 0
                            post { transfer.accept(o) }
                        }
                        "begin","saved" -> transfer.fileReply(o)
                        "notice","fail" -> {
                            val reason = o.optString("message","Проверь окно на Маке").take(230)
                            lastNotice = reason
                            post {
                                audioPending = false
                                transfer.abortDownload()
                                if (info == null) failure(reason,false) else message(reason)
                            }
                        }
                        "end" -> post { failure(lastNotice ?: "Сеанс завершён на Маке",false) }
                        "pong" -> {
                            val elapsed = contact-o.getLong("t")
                            post { ping = elapsed.coerceIn(0,60000) }
                        }
                    }
                }
            }
        }
        override fun run() {
            if (session !== this) return
            val now = SystemClock.elapsedRealtime()
            if ((!ready || incoming!=null) && now-waitingSince > 17000L) {
                failure("Не удалось получить видео. Проверь доступ к записи экрана на Маке.",false)
                return
            }
            if (now-contact > 12500L) { failure("Связь с Маком прервалась",true); return }
            link.send(command("ping","t" to now))
            val dt = (now-last).coerceAtLeast(1)
            last = now
            val sample=meter.sample(dt)
            fps=sample.fps
            sourceFps=((received.getAndSet(0)*1000L+dt/2)/dt).toInt()
            displayDelay=sample.delay
            hardwareDecoder=video.hardware
            rate = bytes.getAndSet(0) * .008f / dt
            if (ready && incoming==null) adaptive.sample(
                ping,video.drops.getAndSet(0),sourceFps,sample.fps,sample.delay
            )?.let {
                link.send(command("quality","value" to it))
            } else if (incoming!=null) link.send(command("refresh"))
            main.postDelayed(this,1600)
        }
        override fun close() {
            main.removeCallbacks(this)
            link.close()
            sound.close()
            video.close()
            runCatching { wifi?.release() }
        }
    }
}
