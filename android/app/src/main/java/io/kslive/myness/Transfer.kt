package io.kslive.myness

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import android.util.Base64
import androidx.compose.runtime.*
import org.json.JSONObject
import java.io.*
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

const val FILE_LIMIT = 4L*1024*1024*1024
fun safeLeaf(name: String): Boolean =
    name.isNotBlank() && name == name.trim() && !name.startsWith('.') &&
        name.toByteArray().size <= 214 && name.none {
            it.isISOControl() || it in "/:\\" || it in '\u202a'..'\u202e' || it in '\u2066'..'\u2069'
        }
data class Offer(val name: String, val size: Long, val token: String)
data class Saved(val name: String, val file: File)

/** No storage permission, shell paths, background clipboard polling or shared inbox.
 * SAF handles both pickers. Downloads stay in private staging until explicitly saved. */
class Transfer(private val app: Application, private val notify: (String) -> Unit): Closeable {
    private val ui = Handler(Looper.getMainLooper())
    private val resolver = app.contentResolver
    private val dir get() = File(app.cacheDir,"incoming").apply { mkdirs() }
    private var upload: Thread? = null
    private var incoming: Incoming? = null
    @Volatile private var closed = false
    var status by mutableStateOf<String?>(null); private set
    var offer by mutableStateOf<Offer?>(null)
    var export by mutableStateOf<Saved?>(null); private set
    val busy get() = status != null || offer != null || export != null
    private fun post(action: () -> Unit) { ui.post { if (!closed) action() } }
    private fun fail() { status=null; notify("Не удалось передать файл. Проверь размер, имя и доступное место.") }
    fun accept(reply: JSONObject) {
        if (closed || busy) return
        try {
            if (reply.getString("op") == "offer") {
                val value = Offer(reply.getString("name"),reply.getLong("size"),reply.getString("token"))
                require(safeLeaf(value.name) && value.size in 0..FILE_LIMIT && value.token.length in 1..160)
                offer = value
                return
            }
            val content = reply.getJSONObject("data")
            val text = content.getString("value")
            when (content.getString("kind")) {
                "text" -> {
                    require(text.toByteArray().size <= 1024*1024)
                    app.getSystemService(ClipboardManager::class.java).setPrimaryClip(
                        ClipData.newPlainText("Myness",text))
                    notify("Скопировано с Мака")
                }
                "png" -> {
                    require(text.length <= 8*1024*1024)
                    status = "Получаю изображение"
                    thread(isDaemon=true) {
                        try {
                            val data = Base64.decode(text,Base64.DEFAULT)
                            require(data.take(8) == byteArrayOf(-119,80,78,71,13,10,26,10).toList())
                            val file = File.createTempFile("clip-", ".bin", dir)
                            file.writeBytes(data)
                            ui.post {
                                if (closed) file.delete() else {
                                    status = null
                                    export = Saved("Myness.png",file)
                                }
                            }
                        } catch (_: Exception) { post(::fail) }
                    }
                }
            }
        } catch (_: Exception) { notify("Не удалось скопировать данные с Мака") }
    }

    private class Incoming(val request: Offer, val temp: File) {
        var out: OutputStream? = null
        var count = 0L
        var progress = -1
    }
    @Synchronized fun receive(send: (JSONObject) -> Boolean) {
        val request = offer ?: return
        offer = null
        try {
            require(dir.usableSpace > request.size+8*1024*1024)
            incoming = Incoming(request,File.createTempFile("file-", ".part",dir))
            status = "Получаю файл"
            check(send(command("get","token" to request.token)))
        } catch (_: Exception) { abortDownload(); fail() }
    }
    @Synchronized fun block(bytes: ByteArray) {
        val part = incoming ?: return
        val out = part.out ?: return
        try {
            require(bytes.isNotEmpty() && part.count+bytes.size <= part.request.size)
            out.write(bytes)
            part.count += bytes.size
            val pct = (part.count * 100/part.request.size).toInt()
            if (pct != part.progress) {
                part.progress = pct
                post { if (incoming === part) status = "Получаю · $pct%" }
            }
        } catch (_: Exception) { post { abortDownload(); fail() } }
    }
    @Synchronized fun fileReply(o: JSONObject) {
        val part = incoming ?: return
        try {
            require(part.request.name == o.getString("name"))
            when (o.getString("op")) {
                "begin" -> {
                    require(o.getLong("size")==part.request.size && part.out == null)
                    part.out=part.temp.outputStream().buffered()
                }
                "saved" -> {
                    require(part.out!=null && part.count == part.request.size)
                    part.out!!.close()
                    incoming = null
                    ui.post {
                        if (closed) part.temp.delete() else {
                            status=null; export=Saved(part.request.name,part.temp)
                        }
                    }
                }
            }
        } catch (_: Exception) { post { abortDownload(); fail() } }
    }
    @Synchronized fun abortDownload() {
        val item = incoming ?: return
        incoming = null
        runCatching { item.out?.close() }
        item.temp.delete()
        status = null
    }
    fun save(uri: Uri?) {
        val result = export ?: return
        export = null
        if (uri == null) { result.file.delete(); return }
        status = "Сохраняю файл"
        thread(name="Myness export",isDaemon=true) {
            try {
                check(uri.scheme=="content")
                checkNotNull(resolver.openOutputStream(uri,"wt")).use { out ->
                    result.file.inputStream().use { source -> source.copyTo(out,65536) }
                }
                post { status=null; notify("Файл сохранён") }
            } catch (_: Exception) { post(::fail) }
            finally { result.file.delete() }
        }
    }
    fun sendFile(uri: Uri, endpoint: Endpoint, peer: Peer, vault: Vault) {
        if (busy || closed || peer.key.isBlank() || endpoint.id != peer.id) return
        status="Подготовка файла"
        upload = thread(name="Myness upload",isDaemon=true) {
            var link: Link? = null
            val begin = CountDownLatch(1)
            val saved = CountDownLatch(1)
            val issue = java.util.concurrent.atomic.AtomicReference<String?>()
            fun problem(text: String) {
                issue.compareAndSet(null,text)
                begin.countDown()
                saved.countDown()
            }
            try {
                require(uri.scheme=="content")
                val (name,reported) = checkNotNull(resolver.query(uri,
                    arrayOf(OpenableColumns.DISPLAY_NAME,OpenableColumns.SIZE),null,null,null)).use { cursor ->
                    require(cursor.moveToFirst())
                    val title = cursor.getColumnIndexOrThrow(OpenableColumns.DISPLAY_NAME)
                    val length = cursor.getColumnIndex(OpenableColumns.SIZE)
                    require(!cursor.isNull(title))
                    cursor.getString(title) to if (length<0 || cursor.isNull(length)) -1L else cursor.getLong(length)
                }
                require(safeLeaf(name))
                // Providers may still report a null or stale SIZE after a file was
                // created. Measure the same descriptor that supplies the contents.
                checkNotNull(resolver.openAssetFileDescriptor(uri,"r")).use { descriptor ->
                    val size = descriptor.length.takeIf { it>=0L } ?: reported
                    require(size in 0..FILE_LIMIT)
                    descriptor.createInputStream().buffered().use { source ->
                        lateinit var channel: Link
                        channel = Link(endpoint,vault,peer.key,{false},{_,_->
                            channel.send(command("put","name" to name,"size" to size))
                        },{packet->
                            val response=packet.json()
                            when(response.getString("op")) {
                                "begin" -> {
                                    require(response.getString("name")==name && response.getLong("size")==size)
                                    begin.countDown()
                                }
                                "saved" -> saved.countDown()
                                "fail" -> problem(response.optString("message","Мак не принял файл"))
                            }
                        },::problem)
                        link=channel
                        if (closed || Thread.interrupted()) throw InterruptedException()
                        channel.start()
                        check(begin.await(20,TimeUnit.SECONDS) && issue.get()==null)
                        var sent=0L
                        var reported=-1
                        val block=ByteArray(65536)
                        while (sent<size) {
                            if (closed || Thread.interrupted()) throw InterruptedException()
                            val n = source.read(block,0,minOf(65536L,size-sent).toInt())
                            require(n>0)
                            channel.sendFileBlock(block.copyOf(n))
                            sent += n
                            val pct=(sent*100/size).toInt()
                            if (pct != reported) {
                                reported=pct
                                post { status="Отправляю · $pct%" }
                            }
                        }
                        require(source.read()==-1)
                        check(channel.send(command("done")))
                        check(saved.await(60,TimeUnit.SECONDS) && issue.get()==null)
                    }
                }
                post { status=null; notify("Файл на Маке в папке Myness Files") }
            } catch (_: Exception) {
                post { status=null; issue.get()?.let(notify) ?: fail() }
            } finally { link?.close() }
        }
    }
    fun disconnect() { offer=null; abortDownload() }
    override fun close() {
        closed = true
        disconnect()
        export?.file?.delete()
        upload?.interrupt()
    }
}
