package io.kslive.myness

import android.media.*
import android.os.Build
import android.os.SystemClock
import android.view.Surface
import java.io.Closeable
import java.util.concurrent.atomic.AtomicInteger

/** Codec callbacks and input submission are serialized on this looper. The GL
 * consumer owns a second thread so waiting for presentation cannot hold up the
 * decoder. Only compressed data is queued, with a hard bound and IDR recovery. */
class VideoWorker(
    private val surface: Surface,
    private val refresh: () -> Unit,
    private val first: (VideoSize) -> Unit,
    private val delivered: (Long) -> Unit,
    private val failed: (String) -> Unit
): Closeable {
    private class Frame(val size:VideoSize,val packet:Packet,val ptsUs:Long=System.nanoTime()/1000) {
        val key=packet.kind==Packet.KEY
        val unit by lazy(LazyThreadSafetyMode.NONE) { AccessUnit.parse(packet.bytes,key,size.hevc) }
    }
    private val pending=java.util.ArrayDeque<Frame>()
    private val free=java.util.ArrayDeque<Int>()
    private var wantSync=true
    private var incoming:VideoSize?=null
    private var lastRequest=0L
    val drops=AtomicInteger()
    @Volatile var hardware:Boolean?=null
        private set
    @Volatile private var closed=false
    private val scheduled=java.util.concurrent.atomic.AtomicBoolean()
    private var decoder:MediaCodec?=null
    private var size:VideoSize?=null
    private var headers:Array<ByteArray>?=null
    @Volatile private var lastPresented:VideoSize?=null
    private var renderer:VideoSurface?=null
    private var profile=0 // low latency, default hardware configuration, software
    private val worker=android.os.HandlerThread("Myness decoder",android.os.Process.THREAD_PRIORITY_DISPLAY).apply { start() }
    private val handler=android.os.Handler(worker.looper)
    private var waitingSince=0L
    private var output=-1
    private var presentationUs=0L
    private val display=Runnable {
        if (closed) return@Runnable
        val index=output
        val codec=decoder ?: return@Runnable
        if (index<0) return@Runnable
        output=-1
        try {
            val current=checkNotNull(size)
            renderer?.queued(current,presentationUs)
            codec.releaseOutputBuffer(index,true)
            if (renderer==null) presented(current,presentationUs*1000L)
        } catch (_:Exception) { recover() }
    }
    private val callback=object:MediaCodec.Callback() {
        override fun onInputBufferAvailable(codec:MediaCodec,index:Int) {
            if (closed || codec!==decoder) return
            free.addLast(index)
            consume()
        }
        override fun onOutputBufferAvailable(codec:MediaCodec,index:Int,info:MediaCodec.BufferInfo) {
            if (closed || codec!==decoder) return
            try {
                waitingSince=0L
                if (info.flags and (MediaCodec.BUFFER_FLAG_CODEC_CONFIG or MediaCodec.BUFFER_FLAG_END_OF_STREAM)!=0) {
                    codec.releaseOutputBuffer(index,false)
                    return
                }
                // During a burst retain the newest decoded picture, not a backlog
                // of stale images. Predictive compressed frames still get decoded.
                if (output>=0) codec.releaseOutputBuffer(output,false)
                else handler.post(display)
                output=index
                presentationUs=info.presentationTimeUs
            } catch (_:Exception) { recover() }
        }
        override fun onError(codec:MediaCodec,e:MediaCodec.CodecException) {
            if (!closed && codec===decoder) recover()
        }
        override fun onOutputFormatChanged(codec:MediaCodec,format:MediaFormat) {}
    }
    private val watchdog=object:Runnable {
        override fun run() {
            if (closed) return
            val noInput=free.isEmpty() && synchronized(pending){pending.isNotEmpty()}
            if (renderer?.healthy()==false) recover(skipRenderer=true)
            else if (waitingSince!=0L && SystemClock.uptimeMillis()-waitingSince>1500 &&
                (lastPresented==null || noInput)) recover()
            if(!closed) handler.postDelayed(this,500)
        }
    }
    init {
        handler.post {
            if (!closed) {
                renderer=VideoSurface.open(surface,::presented)
                handler.postDelayed(watchdog,500)
            }
        }
    }

    private fun consume() {
        try {
            while (!closed && surface.isValid) {
                val frame=synchronized(pending) { pending.peekFirst() } ?: return
                val unit=frame.unit
                val csd=unit.csd
                if (csd!=null && (decoder==null || size!=frame.size || !csd.contentDeepEquals(headers))) {
                    releaseCodec()
                    decoder=makeCodec(frame.size,csd)
                    size=frame.size
                    headers=csd
                    lastPresented=null
                }
                val codec=decoder
                if (codec==null || frame.size!=size) {
                    synchronized(pending) { if(pending.peekFirst()===frame) pending.removeFirst() }
                    continue
                }
                if (free.isEmpty()) return
                // A resize or queue reset may have superseded the frame during configure.
                if (!synchronized(pending) {
                    if (pending.peekFirst()===frame) {pending.removeFirst();true} else false
                }) continue
                val index=free.removeFirst()
                val input=checkNotNull(codec.getInputBuffer(index))
                val n=unit.bytes.size-unit.offset
                input.clear()
                require(n<=input.remaining())
                input.put(unit.bytes,unit.offset,n)
                codec.queueInputBuffer(index,0,n,frame.ptsUs,
                    if (frame.key) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
                if(waitingSince==0L) waitingSince=SystemClock.uptimeMillis()
            }
        } catch (_:Exception) { recover() }
    }
    private fun recover(skipRenderer:Boolean=false) {
        if (closed) return
        releaseCodec()
        if (!surface.isValid) return
        if ((skipRenderer || profile>=2) && renderer!=null) {
            renderer?.close()
            renderer=null
            profile=0
        } else if (profile<2) profile++
        else {
            failed("Не удалось декодировать видео. Попробуй качество «Легко».")
            close()
            return
        }
        synchronized(pending) { pending.clear();wantSync=true;lastRequest=SystemClock.elapsedRealtime() }
        refresh()
    }

    private fun makeCodec(s: VideoSize, csd: Array<ByteArray>): MediaCodec {
        val codec = if (profile<2) MediaCodec.createDecoderByType(s.mime) else {
            val info = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.firstOrNull {
                !it.isEncoder && it.supportedTypes.any { type -> type.equals(s.mime,true) } &&
                    (if (Build.VERSION.SDK_INT >= 29) it.isSoftwareOnly else
                        it.name.startsWith("OMX.google.") || it.name.startsWith("c2.android."))
            } ?: error("No software decoder for ${s.mime}")
            MediaCodec.createByCodecName(info.name)
        }
        try {
            val format = MediaFormat.createVideoFormat(s.mime, s.width, s.height)
            csd.forEachIndexed { index, bytes ->
                format.setByteBuffer("csd-$index",java.nio.ByteBuffer.wrap(bytes))
            }
            if (profile==0) {
                format.setInteger(MediaFormat.KEY_PRIORITY,0)
                format.setFloat(MediaFormat.KEY_OPERATING_RATE,60f)
            }
            format.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE,
                (s.width * s.height).coerceIn(1024 * 1024,10 * 1024 * 1024))
            if (profile==0 && Build.VERSION.SDK_INT >= 30 && codec.codecInfo.getCapabilitiesForType(s.mime)
                    .isFeatureSupported(MediaCodecInfo.CodecCapabilities.FEATURE_LowLatency))
                format.setInteger(MediaFormat.KEY_LOW_LATENCY,1)
            codec.setCallback(callback,handler)
            codec.configure(format,renderer?.surface ?: surface,null,0)
            codec.start()
            hardware=if(Build.VERSION.SDK_INT>=29) codec.codecInfo.isHardwareAccelerated else null
            return codec
        } catch (e: Exception) {
            runCatching { codec.release() }
            throw e
        }
    }
    private fun presented(frame:VideoSize,stamp:Long) {
        if(closed)return
        delivered(stamp)
        if (lastPresented!=frame) {
            lastPresented=frame
            first(frame)
        }
    }
    private fun releaseCodec() {
        handler.removeCallbacks(display)
        output=-1
        free.clear()
        waitingSince=0
        val c=decoder ?: return
        decoder=null
        runCatching { c.stop() }
        runCatching { c.release() }
    }
    fun push(s:VideoSize,p:Packet) {
        val now=SystemClock.elapsedRealtime()
        var ask=false
        synchronized(pending) {
            if(closed) return
            if (s!=incoming || pending.size>=8) {
                if(incoming==s) drops.incrementAndGet()
                pending.clear()
                wantSync=true
                incoming=s
            }
            if (p.kind==Packet.KEY) {
                wantSync=false
                pending.clear()
            }
            if(!wantSync) pending.addLast(Frame(s,p))
            else if(now-lastRequest>500) { lastRequest=now;ask=true }
        }
        if(ask) refresh()
        if(scheduled.compareAndSet(false,true)) handler.post {
            scheduled.set(false)
            consume()
        }
    }
    override fun close() {
        synchronized(pending) {
            if (closed) return
            closed=true
            pending.clear()
        }
        handler.postAtFrontOfQueue {
            releaseCodec()
            renderer?.close()
            worker.quit()
        }
    }
}

class Sound: Closeable {
    private var track: AudioTrack? = null
    private var closed = false
    @Synchronized fun play(data: ByteArray) {
        if (closed || data.isEmpty() || data.size % 4 != 0) return
        val output = track ?: run {
            val layout = AudioFormat.CHANNEL_OUT_STEREO
            val enc = AudioFormat.ENCODING_PCM_16BIT
            val buffer = maxOf(4800*4,AudioTrack.getMinBufferSize(48000,layout,enc))
            AudioTrack.Builder().setAudioAttributes(AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build())
                .setAudioFormat(AudioFormat.Builder().setSampleRate(48000).setChannelMask(layout)
                    .setEncoding(enc).build())
                .setBufferSizeInBytes(buffer).setTransferMode(AudioTrack.MODE_STREAM)
                .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
                .build().also { track = it; it.play() }
        }
        output.write(data,0,data.size,AudioTrack.WRITE_NON_BLOCKING)
    }
    @Synchronized fun mute() {
        track?.let { t -> runCatching { t.pause(); t.flush() }; runCatching { t.release() } }
        track = null
    }
    @Synchronized override fun close() { closed = true; mute() }
}
