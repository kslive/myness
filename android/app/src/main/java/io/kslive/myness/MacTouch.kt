package io.kslive.myness

import android.os.SystemClock
import android.view.MotionEvent
import android.view.ViewConfiguration
import kotlin.math.*

/** A scroll has a fixed target in Mac coordinates. Continuously changing that
 * target can make a long swipe scroll several panes or cross an app boundary. */
internal class Wheel(private val stream:Stream) {
    private var dx=0.0
    private var dy=0.0
    fun reset(){ dx=0.0; dy=0.0 }
    fun scroll(at:Point, x:Double, y:Double, flags:Int=0) {
        if (!x.isFinite() || !y.isFinite()) return
        dx+=x.coerceIn(-3600.0,3600.0)
        dy+=y.coerceIn(-3600.0,3600.0)
        val wholeX=dx.toInt()
        val wholeY=dy.toInt()
        dx-=wholeX; dy-=wholeY
        if(wholeX!=0 || wholeY!=0) stream.event(3,at,flags=flags,n=wholeY,z=wholeX)
    }
}

internal class MacTouch(private val view:RemoteView):Runnable {
    private enum class Mode { IDLE, ONE, TWO, DRAG, SCROLL, ZOOM, THREE, FINISHED }
    private val stream get()=view.stream
    private val density get()=view.resources.displayMetrics.density.toDouble()
    private val slop get()=ViewConfiguration.get(view.context).scaledTouchSlop.toDouble()
    private val wheel=Wheel(stream)
    private var mode=Mode.IDLE
    private var downTime=0L
    private var previousTime=0L
    private var lastTap=0L
    private var taps=0
    private var start=Point(0.0,0.0)
    private var previous=start
    private var anchor=start
    private var previousTap=start
    private var initialSpan=0.0
    private var lastSpan=0.0
    private var flags=0
    private var velocity=Point(0.0,0.0)
    private var flingAt=0L
    private var axis=0
    val pressing get() = mode!=Mode.IDLE
    private fun centroid(e:MotionEvent,n:Int):Point {
        var x=0.0; var y=0.0
        repeat(n) { x+=e.getX(it); y+=e.getY(it) }
        return Point(x/n,y/n)
    }
    private fun span(e:MotionEvent)=hypot((e.getX(1)-e.getX(0)).toDouble(),(e.getY(1)-e.getY(0)).toDouble())
    private fun click(right:Boolean) {
        val button=if (right) 1 else 0
        val count=if (right) 1 else taps
        stream.event(1,anchor,button,flags,count)
        stream.event(2,anchor,button,flags,count)
    }
    fun stopFling() {
        view.removeCallbacks(this)
        velocity=Point(0.0,0.0)
        flingAt=0
    }
    fun reset() {
        stopFling()
        wheel.reset()
        mode=Mode.IDLE; lastTap=0; taps=0
    }
    private fun begin(e:MotionEvent,r:Viewport,n:Int) {
        stopFling()
        wheel.reset()
        axis=0
        flags=modifiers(e.metaState)
        start=centroid(e,n); previous=start
        previousTime=e.eventTime
        if (n==1) {
            downTime=e.eventTime
            anchor=r.normalized(start)
            taps=if (lastTap!=0L && e.eventTime-lastTap in 0..ViewConfiguration.getDoubleTapTimeout().toLong() &&
                (previousTap-start).length<18*density) (taps+1).coerceAtMost(3) else 1
            lastTap=0
            mode=Mode.ONE
        } else {
            if (mode==Mode.DRAG) stream.event(2,r.normalized(centroid(e,1)),0,flags,taps)
            if (n==2) {
                initialSpan=span(e)
                lastSpan=initialSpan
                mode=Mode.TWO
            } else mode=if (n==3 && stream.target.window==null && stream.control) Mode.THREE else Mode.FINISHED
        }
    }
    private fun step(e:MotionEvent, r:Viewport) {
        if (mode==Mode.FINISHED || mode==Mode.IDLE) return
        val n=e.pointerCount
        val p=centroid(e,n)
        val travel=p-start
        if (mode==Mode.THREE) {
            if (n==3 && travel.length>=66*density) {
                // In the full desktop only, ask macOS for its native Spaces commands.
                val code=if (abs(travel.x)>abs(travel.y)) {
                    if (travel.x<0) 124 else 123
                } else if (travel.y<0) 126 else 125
                stream.press(code,CTRL)
                mode=Mode.FINISHED
            }
            return
        }
        val span=if (n==2) span(e) else 0.0
        if (mode==Mode.TWO && n==2) {
            val spread=abs(span-initialSpan)
            if (max(spread,travel.length)<slop) return
            mode=if (!stream.control || r.zoom>1.001 || spread>travel.length*.8)
                Mode.ZOOM else Mode.SCROLL
            if (mode==Mode.SCROLL) anchor=r.normalized(start)
        }
        if (mode==Mode.ONE && n==1) {
            if (travel.length<slop) return
            mode=when {
                !stream.control -> Mode.ZOOM
                taps>1 || e.eventTime-downTime>=320 -> {
                    stream.event(1,anchor,0,flags,taps)
                    Mode.DRAG
                }
                else -> Mode.SCROLL
            }
        }
        val delta=p-previous
        when(mode) {
            Mode.SCROLL -> {
                if (axis==0 && travel.length>=slop) axis=when {
                    abs(travel.y)>abs(travel.x)*2.1 -> 1
                    abs(travel.x)>abs(travel.y)*2.1 -> 2
                    else -> 3
                }
                val d=Point(if(axis==1) 0.0 else delta.x, if(axis==2) 0.0 else delta.y)
                // Scale to the logical Mac window, independent of encoder quality.
                val factor=(stream.info?.window?.height?.takeIf{it>0}?.div(r.h) ?: (1.55/density))
                    .coerceIn(.4/density,4.0/density)
                val remote=d*factor
                wheel.scroll(anchor,remote.x,remote.y,flags)
                val elapsed=e.eventTime-previousTime
                if (elapsed>75L) velocity=Point(0.0,0.0)
                else if (elapsed>0 && d.length>0) velocity=velocity*.35 + remote*(650.0/elapsed)
                if (d.length==0.0) return
            }
            Mode.DRAG -> if(delta.length>.1) stream.event(0,r.normalized(p),flags=flags,n=taps)
            Mode.ZOOM -> {
                val ratio=if (lastSpan>1 && span>1) span/lastSpan else 1.0
                view.transform(r.transform(ratio,previous,p))
                lastSpan=span
            }
            else -> return
        }
        previous=p; previousTime=e.eventTime
    }
    fun touch(e:MotionEvent,r:Viewport):Boolean {
        when(e.actionMasked) {
            MotionEvent.ACTION_DOWN -> begin(e,r,1)
            MotionEvent.ACTION_POINTER_DOWN -> if (mode!=Mode.FINISHED && mode!=Mode.IDLE) begin(e,r,e.pointerCount)
            MotionEvent.ACTION_MOVE -> step(e,r)
            MotionEvent.ACTION_UP,MotionEvent.ACTION_POINTER_UP -> {
                step(e,r)
                when(mode) {
                    Mode.ONE -> if (stream.control) {
                        val context=e.eventTime-downTime>=ViewConfiguration.getLongPressTimeout()
                        click(context)
                        if (!context) { lastTap=e.eventTime; previousTap=start }
                    }
                    Mode.TWO -> if (stream.control && e.eventTime-downTime<450) click(true)
                    Mode.DRAG -> stream.event(2,r.normalized(centroid(e,1)),0,flags,taps)
                    Mode.SCROLL -> if (e.eventTime-previousTime in 0..65 && velocity.length>250 && flags==0) {
                        velocity=velocity*(min(2850.0,velocity.length)/velocity.length)
                        flingAt=SystemClock.uptimeMillis()
                        view.postOnAnimation(this)
                    }
                    else -> Unit
                }
                mode=if(e.actionMasked==MotionEvent.ACTION_UP) Mode.IDLE else Mode.FINISHED
            }
            MotionEvent.ACTION_CANCEL -> view.cancelInput()
        }
        return true
    }
    override fun run() {
        if (!view.isAttachedToWindow || !view.hasWindowFocus() || !stream.ready || !stream.control || flingAt==0L) return
        val now=SystemClock.uptimeMillis()
        val dt=(now-flingAt).coerceIn(1L,40L)/1000.0
        flingAt=now
        val factor=exp(-7.8*dt)
        val delta=velocity*((1-factor)/7.8)
        wheel.scroll(anchor,delta.x,delta.y)
        velocity=velocity*factor
        if (velocity.length>32) view.postOnAnimation(this)
    }
}
