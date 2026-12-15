package io.kslive.myness

import org.json.JSONObject
import java.io.Closeable
import java.io.IOException
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread

class Packet(val kind: Int, val bytes: ByteArray) {
    var pace = 0
    fun json() = JSONObject(bytes.toString(Charsets.UTF_8))
    companion object {
        const val META = 0
        const val KEY = 1
        const val FRAME = 2
        const val AUDIO = 3
        const val FILE = 4
    }
}
class NativeLink(private val verify: (String) -> Boolean) {
    companion object { init { System.loadLibrary("myness_link") } }
    @Suppress("unused") fun confirm(code: String): Boolean = verify(code)
    external fun generate(): ByteArray
    external fun create(): Long
    external fun connect(handle: Long, identity: ByteArray, address: String, port: Int, service: String, expected: String): String
    external fun read(handle: Long): Packet
    external fun write(handle: Long, kind: Int, data: ByteArray)
    external fun close(handle: Long)
}

/** A single connection owns exactly one reader, one writer and one cancellable socket.
 * Callbacks run off the main thread. The UI only submits bounded messages.
 */
class Link(
    private val endpoint: Endpoint, private val vault: Vault, private val expected: String,
    confirm: (String) -> Boolean, private val ready: (String, JSONObject) -> Unit,
    private val receive: (Packet) -> Unit, private val lost: (String) -> Unit
) : Closeable {
    private val native = NativeLink(confirm)
    private val handle = native.create()
    private val dead = AtomicBoolean()
    private val queue = ArrayBlockingQueue<Packet>(128)
    private val sender = AtomicReference<Thread?>()
    fun start() {
        thread(isDaemon = true, name = "Myness receiver") {
            try {
                if (dead.get()) return@thread
                val raw = try { vault.identity { native.generate() } }
                    catch (_: Exception) { throw IOException("Не удалось открыть ключ устройства в Android.") }
                val key = try {
                    native.connect(handle, raw, endpoint.host, endpoint.port, endpoint.id, expected)
                } finally { raw.fill(0) }
                val hello = native.read(handle)
                if (hello.kind != Packet.META) throw IOException("Нужен Myness Bridge")
                val msg = hello.json()
                if (msg.optString("op") != "hello" || msg.optInt("v") != PROTOCOL)
                    throw IOException("Версия Bridge несовместима. Обнови Myness Bridge на Маке.")
                if (dead.get()) return@thread
                val writer = thread(start = false, isDaemon = true, name = "Myness sender") {
                    try {
                        while (!dead.get()) {
                            val p = queue.take()
                            if (p.pace > 0) Thread.sleep(p.pace.toLong())
                            native.write(handle, p.kind, p.bytes)
                        }
                    } catch (_: InterruptedException) { /* closed */ }
                    catch (e: Exception) { fail(e) }
                }
                sender.set(writer)
                if (dead.get()) return@thread
                writer.start()
                ready(key,msg)
                while (!dead.get()) receive(native.read(handle))
            } catch (e: Exception) { fail(e) }
            finally { close() }
        }
    }
    fun send(cmd: JSONObject, move: Boolean = false, pace: Int = 0): Boolean {
        if (dead.get()) return false
        // Sacrifice intermediate moves before risking a lost pointer/key release.
        if (move && queue.remainingCapacity() < 32) return false
        if (!queue.offer(Packet(Packet.META,cmd.toString().toByteArray()).also { it.pace = pace.coerceIn(0,20) })) {
            fail(IOException("Мак не успевает принимать команды. Переподключись."))
            return false
        }
        return true
    }
    fun sendFileBlock(data: ByteArray) {
        while (!dead.get()) {
            if (queue.offer(Packet(Packet.FILE,data),250,java.util.concurrent.TimeUnit.MILLISECONDS)) return
        }
        throw IOException("Передача прервана")
    }
    private fun fail(e: Exception) {
        if (terminate()) lost(if (e is IOException) e.message ?: "Нет связи с Маком" else "Bridge прислал неверные данные.")
    }
    private fun terminate(): Boolean {
        if (!dead.compareAndSet(false,true)) return false
        native.close(handle)
        sender.get()?.interrupt()
        queue.clear()
        return true
    }
    override fun close() { terminate() }
}
