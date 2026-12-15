package io.kslive.myness

import android.graphics.SurfaceTexture
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.GLES11Ext.GL_TEXTURE_EXTERNAL_OES
import android.opengl.GLES20.*
import android.os.Handler
import android.os.HandlerThread
import java.util.ArrayDeque
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import android.os.SystemClock
import android.view.Surface
import java.io.Closeable
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicLong

/** Never blank an existing picture for a single empty decoder output. A genuinely
 * black screen, including a final static frame, must become visible promptly. */
internal class BlackFrameGate {
    private var hasImage=false
    private var firstBlack:Long?=null
    fun accept(black:Boolean,now:Long):Boolean {
        if (!black) {
            firstBlack=null
            hasImage=true
            return true
        }
        if (!hasImage) return true
        if (firstBlack==null) firstBlack=now
        return due(now)
    }
    fun due(now:Long):Boolean {
        val since=firstBlack ?: return false
        if (now-since<85) return false
        firstBlack=null
        hasImage=false
        return true
    }
}

/** A continuous EGL producer keeps the SurfaceView alive while codecs switch.
 * Give display work its own looper. Probe only 24×14 pixels on the GPU,
 * without copying or storing a screenshot. Use direct MediaCodec on devices
 * where the EGL path cannot be initialized. */
internal class VideoSurface private constructor(private val onFrame:(VideoSize,Long)->Unit) : Closeable {
    private var display=EGL14.EGL_NO_DISPLAY
    private var context=EGL14.EGL_NO_CONTEXT
    private var target=EGL14.EGL_NO_SURFACE
    private var program=0
    private var matrix=0
    private var fbo=0
    private var texture=0
    private val dimensions=IntArray(2)
    private var decoderSurface:Surface?=null
    private var input:SurfaceTexture?=null
    val surface:Surface get()=checkNotNull(decoderSurface)
    private val coordinates=FloatArray(16)
    private val gate=BlackFrameGate()
    private val probe=ByteBuffer.allocateDirect(W*H*4)
    private val vertices=ByteBuffer.allocateDirect(32).order(ByteOrder.nativeOrder()).asFloatBuffer().apply {
        put(floatArrayOf(-1f,-1f, 1f,-1f, -1f,1f, 1f,1f)); position(0)
    }
    // Do not schedule decoded frame delivery on the UI looper. A touch/resize
    // or a busy GPU must not stall receipt of the next compressed frame.
    private val worker=HandlerThread("Myness display",android.os.Process.THREAD_PRIORITY_DISPLAY).apply { start() }
    private val handler=Handler(worker.looper)
    @Volatile private var closed=false
    @Volatile private var broken=false
    private val waiting=AtomicLong()
    private val formats=ArrayDeque<Pair<Long,VideoSize>>()
    private var lastTimestamp=0L
    private var heldSize:VideoSize?=null
    private var deadline=0L
    private val flush=Runnable { deadline=0L; draw(false) }
    companion object {
        private const val W=24
        private const val H=14
        fun open(out:Surface, onFrame:(VideoSize,Long)->Unit):VideoSurface? {
            val result=VideoSurface(onFrame)
            val started=CountDownLatch(1)
            var success=false
            result.handler.post {
                try { result.start(out);success=true }
                catch (_:Exception) { result.broken=true }
                finally { started.countDown() }
            }
            try {
                if (started.await(2,TimeUnit.SECONDS) && success) return result
            } catch (e:InterruptedException) {
                result.close()
                throw e
            }
            result.close()
            return null
        }
        private const val VERTEX="""
            attribute vec2 position;
            uniform mat4 imageMatrix;
            varying vec2 uv;
            void main() {
                uv=(imageMatrix*vec4(position*0.5+0.5,0.0,1.0)).xy;
                gl_Position=vec4(position,0.0,1.0);
            }
        """
        private const val FRAGMENT="""
            #extension GL_OES_EGL_image_external : require
            precision mediump float;
            uniform samplerExternalOES image;
            varying vec2 uv;
            void main() { gl_FragColor=vec4(texture2D(image,uv).rgb,1.0); }
        """
    }
    private fun start(out:Surface) {
        display=EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
        check(display!=EGL14.EGL_NO_DISPLAY && EGL14.eglInitialize(display,null,0,null,0))
        val options=intArrayOf(EGL14.EGL_RENDERABLE_TYPE,EGL14.EGL_OPENGL_ES2_BIT,
            EGL14.EGL_SURFACE_TYPE,EGL14.EGL_WINDOW_BIT,
            EGL14.EGL_RED_SIZE,8,EGL14.EGL_GREEN_SIZE,8,EGL14.EGL_BLUE_SIZE,8,EGL14.EGL_ALPHA_SIZE,8,
            EGL14.EGL_NONE)
        val configs=arrayOfNulls<EGLConfig>(1)
        check(EGL14.eglChooseConfig(display,options,0,configs,0,1,dimensions,0))
        val config=checkNotNull(configs[0])
        context=EGL14.eglCreateContext(display,config,EGL14.EGL_NO_CONTEXT,
            intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION,2,EGL14.EGL_NONE),0)
        check(context!=EGL14.EGL_NO_CONTEXT)
        target=EGL14.eglCreateWindowSurface(display,config,out,intArrayOf(EGL14.EGL_NONE),0)
        check(target!=EGL14.EGL_NO_SURFACE && EGL14.eglMakeCurrent(display,target,target,context))
        EGL14.eglSwapInterval(display,0)
        program=glCreateProgram()
        fun shader(type:Int,code:String) {
            val id=glCreateShader(type)
            glShaderSource(id,code)
            glCompileShader(id)
            glGetShaderiv(id,GL_COMPILE_STATUS,dimensions,0)
            check(dimensions[0]==1)
            glAttachShader(program,id)
            glDeleteShader(id)
        }
        shader(GL_VERTEX_SHADER,VERTEX)
        shader(GL_FRAGMENT_SHADER,FRAGMENT)
        glBindAttribLocation(program,0,"position")
        glLinkProgram(program)
        glGetProgramiv(program,GL_LINK_STATUS,dimensions,0)
        check(dimensions[0]==1)
        glUseProgram(program)
        glVertexAttribPointer(0,2,GL_FLOAT,false,0,vertices)
        glEnableVertexAttribArray(0)
        matrix=glGetUniformLocation(program,"imageMatrix")
        glUniform1i(glGetUniformLocation(program,"image"),0)
        fun makeTexture(type:Int):Int {
            glGenTextures(1,dimensions,0)
            val tex=dimensions[0]
            glBindTexture(type,tex)
            glTexParameteri(type,GL_TEXTURE_MIN_FILTER,GL_LINEAR)
            glTexParameteri(type,GL_TEXTURE_MAG_FILTER,GL_LINEAR)
            glTexParameteri(type,GL_TEXTURE_WRAP_S,GL_CLAMP_TO_EDGE)
            glTexParameteri(type,GL_TEXTURE_WRAP_T,GL_CLAMP_TO_EDGE)
            return tex
        }
        val test=makeTexture(GL_TEXTURE_2D)
        glTexImage2D(GL_TEXTURE_2D,0,GL_RGBA,W,H,0,GL_RGBA,GL_UNSIGNED_BYTE,null)
        glGenFramebuffers(1,dimensions,0)
        fbo=dimensions[0]
        glBindFramebuffer(GL_FRAMEBUFFER,fbo)
        glFramebufferTexture2D(GL_FRAMEBUFFER,GL_COLOR_ATTACHMENT0,GL_TEXTURE_2D,test,0)
        check(glCheckFramebufferStatus(GL_FRAMEBUFFER)==GL_FRAMEBUFFER_COMPLETE)
        glBindFramebuffer(GL_FRAMEBUFFER,0)
        glBindTexture(GL_TEXTURE_2D,0)
        texture=makeTexture(GL_TEXTURE_EXTERNAL_OES)
        check(glGetError()==GL_NO_ERROR)
        val source=SurfaceTexture(texture)
        input=source
        source.setOnFrameAvailableListener({draw(true)},handler)
        decoderSurface=Surface(source)
    }
    fun queued(size:VideoSize,ptsUs:Long) {
        waiting.compareAndSet(0L,SystemClock.uptimeMillis())
        synchronized(formats) {
            if (formats.peekLast()?.second!=size) {
                if (formats.size>=12) formats.removeFirst()
                formats.addLast(ptsUs*1000L to size)
            }
        }
    }
    private fun sizeAt(stamp:Long):VideoSize? = synchronized(formats) {
        while (formats.size>1) {
            val old=formats.removeFirst()
            if (formats.first.first>stamp) { formats.addFirst(old);break }
        }
        formats.peekFirst()?.second
    }
    fun healthy():Boolean {
        val since=waiting.get()
        return !broken && (since==0L || SystemClock.uptimeMillis()-since<1500L)
    }
    private fun black():Boolean {
        glBindFramebuffer(GL_FRAMEBUFFER,fbo)
        glViewport(0,0,W,H)
        glDrawArrays(GL_TRIANGLE_STRIP,0,4)
        probe.position(0)
        glReadPixels(0,0,W,H,GL_RGBA,GL_UNSIGNED_BYTE,probe)
        glBindFramebuffer(GL_FRAMEBUFFER,0)
        check(glGetError()==GL_NO_ERROR)
        for(i in 0 until W*H*4 step 4) {
            if ((probe.get(i).toInt() and 255)>6 || (probe.get(i+1).toInt() and 255)>6 ||
                (probe.get(i+2).toInt() and 255)>6) return false
        }
        return true
    }
    private fun draw(newFrame:Boolean) {
        if (closed || broken) return
        try {
            val now=SystemClock.uptimeMillis()
            if (newFrame) {
                waiting.set(0L)
                val source=checkNotNull(input)
                glBindTexture(GL_TEXTURE_EXTERNAL_OES,texture)
                source.updateTexImage()
                val stamp=source.timestamp
                if (stamp>0 && stamp==lastTimestamp) return
                lastTimestamp=stamp
                heldSize=sizeAt(stamp) ?: return
                source.getTransformMatrix(coordinates)
                glUniformMatrix4fv(matrix,1,false,coordinates,0)
                if (!gate.accept(black(),now)) {
                    if (deadline==0L) {
                        deadline=now+85
                        handler.postAtTime(flush,deadline)
                    }
                    return
                }
                if (deadline!=0L) { handler.removeCallbacks(flush);deadline=0L }
            } else if (!gate.due(now)) return
            check(EGL14.eglQuerySurface(display,target,EGL14.EGL_WIDTH,dimensions,0))
            check(EGL14.eglQuerySurface(display,target,EGL14.EGL_HEIGHT,dimensions,1))
            glViewport(0,0,dimensions[0],dimensions[1])
            glDrawArrays(GL_TRIANGLE_STRIP,0,4)
            check(glGetError()==GL_NO_ERROR && EGL14.eglSwapBuffers(display,target))
            if (!closed) heldSize?.let { onFrame(it,lastTimestamp) }
        } catch (_:Exception) { broken=true }
    }
    override fun close() {
        if (closed) return
        closed=true
        handler.post {
            try { release() } finally { worker.quit() }
        }
    }
    private fun release() {
        input?.setOnFrameAvailableListener(null)
        decoderSurface?.release()
        input?.release()
        if (display!=EGL14.EGL_NO_DISPLAY) {
            EGL14.eglMakeCurrent(display,EGL14.EGL_NO_SURFACE,EGL14.EGL_NO_SURFACE,EGL14.EGL_NO_CONTEXT)
            if(target!=EGL14.EGL_NO_SURFACE) EGL14.eglDestroySurface(display,target)
            if(context!=EGL14.EGL_NO_CONTEXT) EGL14.eglDestroyContext(display,context)
            EGL14.eglReleaseThread()
            EGL14.eglTerminate(display)
        }
    }
}
