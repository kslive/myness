package io.kslive.myness

import org.json.JSONObject

data class VideoSize(val width: Int, val height: Int, val hevc: Boolean) {
    val mime get() = if (hevc) "video/hevc" else "video/avc"
    init { require(width in 32..4096 && height in 32..4096) }
}
data class VideoInfo(val size: VideoSize, val window: Window, val fps: Int, val hardware: Boolean) {
    companion object {
        fun parse(msg: JSONObject, target: Target): VideoInfo {
            val window = Window.parse(msg.getJSONObject("window"))
            require(if (target.window == null) window.isDesktop else target.window.same(window))
            val hevc = when (msg.getString("codec")) {
                "HEVC" -> true
                "H.264" -> false
                else -> error("Неподдерживаемый кодек")
            }
            return VideoInfo(VideoSize(msg.getInt("w"), msg.getInt("h"), hevc), window,
                msg.getInt("fps").coerceIn(1,120), msg.optBoolean("hardware"))
        }
    }
}

/** VideoToolbox sends a count, length-prefixed parameter sets on sync frames and
 * 4-byte big-endian lengths on every NAL. MediaCodec consumes Annex B instead.
 * The packet belongs to the decoder and is converted in place, once.
 */
class AccessUnit(val bytes: ByteArray, val offset: Int, val csd: Array<ByteArray>?) {
    companion object {
        fun parse(data: ByteArray, key: Boolean, hevc: Boolean): AccessUnit {
            var p = 0
            fun next(): Int {
                require(p < data.size)
                return data[p++].toInt() and 255
            }
            val sets = if (key) {
                val count = next()
                require(count == if (hevc) 3 else 2)
                val items = Array(count) {
                    val length = (next() shl 8) or next()
                    require(length in 1..data.size-p)
                    val chunk = ByteArray(length + 4)
                    chunk[3] = 1
                    data.copyInto(chunk, 4, p, p+length)
                    p += length
                    chunk
                }
                if (hevc) arrayOf(items[0] + items[1] + items[2]) else items
            } else null
            val offset = p
            require(data.size-offset >= 5)
            while (p < data.size) {
                val n = (next() shl 24) or (next() shl 16) or (next() shl 8) or next()
                require(n in 1..data.size-p)
                data[p-4] = 0
                data[p-3] = 0
                data[p-2] = 0
                data[p-1] = 1
                p += n
            }
            return AccessUnit(data, offset, sets)
        }
    }
}

/** Slow down quickly, recover cautiously. A quiet desktop need not produce 60 fps. */
class Adaptive(initial: Int) {
    var preference = initial
        private set
    var value = if (initial == 0) 2 else initial
        private set
    private var good = 0
    private var bad = 0
    fun select(setting: Int): Int {
        preference = setting
        good = 0; bad = 0
        value = if (setting == 0) 2 else setting
        return value
    }
    // The Mac only supplies changed frames. An idle desktop or a single slow
    // window is not evidence that the tablet is struggling. Compare like periods.
    fun sample(ping: Long, dropped: Int, received: Int = 0, output: Int = 0, delayMs: Long = -1): Int? {
        if (preference != 0) return null
        val active = received >= 24
        val slow = active && (output*4 < received*3 || delayMs >= 70)
        val severe = active && (output*2 < received || delayMs >= 115)
        // Preserve the 45 fps tier unless the link or renderer is badly behind.
        val overloaded = dropped > 0 || when (value) {
            2 -> ping >= 110 || slow
            else -> ping >= 170 || severe
        }
        bad = if (overloaded) bad + 1 else 0
        val headroom = !active || (output*10 >= received*9 && delayMs < 48)
        good = if (ping in 0..38 && dropped == 0 && headroom) good + 1 else 0
        val next = when {
            bad >= 2 && value == 2 -> 1
            bad >= 2 && value == 1 -> 4
            good >= 8 && value == 4 -> 1
            good >= 8 && value == 1 -> 2
            else -> return null
        }
        good = 0; bad = 0
        value = next
        return value
    }
}
