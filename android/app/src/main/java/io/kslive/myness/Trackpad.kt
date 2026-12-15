package io.kslive.myness

import android.graphics.Rect
import android.os.Build
import android.view.InputDevice
import android.view.MotionEvent
import android.view.ViewConfiguration
import kotlin.math.*

/** Compose may consume generic motion before AndroidView, including mouse wheel,
 * button-only and touchpad gestures. Dispatch to the actual visible video only.
 * Normal touch, letterboxing, overlays and the rest of the app stay in Compose. */
internal class PointerRouter {
    val views=linkedSetOf<RemoteView>()
    private var capture:RemoteView?=null
    private val bounds=Rect()
    private val location=IntArray(2)
    fun remove(view:RemoteView) {
        views.remove(view)
        if (capture===view) capture=null
    }
    fun dispatch(e:MotionEvent):Boolean {
        if (views.isEmpty() || !e.pointingDevice() || e.pointerCount==0) return false
        val action=e.actionMasked
        if (action==MotionEvent.ACTION_DOWN && capture?.pad?.pressed!=true) capture=null
        val held=capture?.takeIf{it.pad.active}
        val v=held ?: views.firstOrNull{
            it.getLocationOnScreen(location)
            it.isShown && it.hasWindowFocus() && it.getLocalVisibleRect(bounds) &&
                bounds.contains((e.rawX-location[0]).toInt(),(e.rawY-location[1]).toInt())
        } ?: return false
        if (!v.hasWindowFocus() || !v.isShown || !v.stream.ready) return false
        v.getLocationOnScreen(location)
        val p=Point((e.rawX-location[0]).toDouble(),(e.rawY-location[1]).toDouble())
        if (held==null && !v.interactive(p)) return false
        if (!v.pad.handle(e,p)) return false
        capture=v.takeIf { it.pad.active }
        return true
    }
}

internal fun MotionEvent.pointingDevice():Boolean =
    isFromSource(InputDevice.SOURCE_MOUSE) || isFromSource(InputDevice.SOURCE_TOUCHPAD) ||
        (pointerCount>0 && getToolType(0)==MotionEvent.TOOL_TYPE_MOUSE)

private val mouseButtons=intArrayOf(MotionEvent.BUTTON_PRIMARY,MotionEvent.BUTTON_SECONDARY,MotionEvent.BUTTON_TERTIARY)
private val primary=MotionEvent.BUTTON_PRIMARY
private val supported=mouseButtons.fold(0,Int::or)
private fun MotionEvent.delta(axis:Int,scale:Boolean=false):Double {
    var value=if(scale) 1.0 else 0.0
    // Each historical entry is an increment on a touchpad, never an absolute.
    for(i in 0..historySize) {
        val x=if(i==historySize) getAxisValue(axis) else getHistoricalAxisValue(axis,0,i)
        if(x.isFinite()) {
            if(scale) { if(x>0) value*=x } else value+=x
        }
    }
    return value
}

internal class Trackpad(private val view:RemoteView) {
    private val stream get()=view.stream
    private var arm:Point?=null
    private var gesture=false
    private var focused=false
    private var buttons=0
    private val counts=IntArray(3)
    private var previousButton=-1
    private var lastTime=0L
    private var lastClick=Point(0.0,0.0)
    private val wheel=Wheel(stream)
    val pressed get()=buttons!=0
    val active get()=pressed || arm!=null || gesture
    fun reset() {
        arm=null; gesture=false; focused=false; buttons=0
        previousButton=-1; lastTime=0L
        wheel.reset()
    }
    private fun button(mask:Int,down:Boolean,pt:Point,flags:Int,time:Long) {
        val code=mouseButtons.indexOf(mask)
        if(code<0 || (buttons and mask!=0)==down) return
        if (down) {
            view.requestFocus()
            val multiple=code==previousButton && time-lastTime in 1..ViewConfiguration.getDoubleTapTimeout().toLong() &&
                (lastClick-pt).length < 8*view.resources.displayMetrics.density
            counts[code]=if(multiple) (counts[code]+1).coerceAtMost(3) else 1
            previousButton=code; lastTime=time; lastClick=pt
            buttons=buttons or mask
        } else {
            buttons=buttons and mask.inv()
            if ((lastClick-pt).length>8*view.resources.displayMetrics.density) lastTime=0
        }
        focused=true
        stream.event(if(down) 1 else 2,view.rect!!.normalized(pt),code,flags,counts[code])
    }
    private fun move(pt:Point,flags:Int) {
        if (!focused) {
            // Bridge ignores MOVE completely before focus or the first click.
            stream.event(8)
            focused=true
        }
        val code=mouseButtons.indexOfFirst { buttons and it!=0 }
        stream.event(0,view.rect!!.normalized(pt),flags=flags,n=if (code<0) 0 else counts[code])
    }
    fun handle(e:MotionEvent,pt:Point):Boolean {
        val r=view.rect ?: return false
        val action=e.actionMasked
        if(!stream.ready || !pt.x.isFinite() || !pt.y.isFinite()) return false
        if(action==MotionEvent.ACTION_CANCEL) { view.cancelInput(); return true }
        if(!active && (!r.contains(pt) || !view.interactive(pt))) return false
        if(view.fingerActive) return true
        val flags=modifiers(e.metaState)
        val pos=r.normalized(pt)
        val bits=e.buttonState and supported
        val classified=if(Build.VERSION.SDK_INT>=34) e.classification else 0
        val dx=if (Build.VERSION.SDK_INT>=34) e.delta(MotionEvent.AXIS_GESTURE_SCROLL_X_DISTANCE) else 0.0
        val dy=if (Build.VERSION.SDK_INT>=34) e.delta(MotionEvent.AXIS_GESTURE_SCROLL_Y_DISTANCE) else 0.0
        val pinch=if (Build.VERSION.SDK_INT>=34) e.delta(MotionEvent.AXIS_GESTURE_PINCH_SCALE_FACTOR,true) else 1.0
        val padSwipe=Build.VERSION.SDK_INT>=34 &&
            (dx!=0.0 || dy!=0.0 || classified==MotionEvent.CLASSIFICATION_TWO_FINGER_SWIPE)
        val padZoom=Build.VERSION.SDK_INT>=34 &&
            (pinch!=1.0 || classified==MotionEvent.CLASSIFICATION_PINCH)
        if(action==MotionEvent.ACTION_DOWN) gesture=false
        if (padSwipe || padZoom || action==MotionEvent.ACTION_SCROLL) {
            view.touch.stopFling()
            arm=null
            gesture=action!=MotionEvent.ACTION_UP && action!=MotionEvent.ACTION_SCROLL &&
                action!=MotionEvent.ACTION_HOVER_MOVE && action!=MotionEvent.ACTION_HOVER_EXIT
            val v=e.delta(MotionEvent.AXIS_VSCROLL)
            val h=e.delta(MotionEvent.AXIS_HSCROLL)
            if (padZoom || (flags and CTRL!=0 && v!=0.0)) {
                val factor=if (padZoom) pinch else exp(v*.115)
                if (factor.isFinite() && factor>0 && factor!=1.0)
                    view.transform(r.transform(factor.coerceIn(.25,4.0),pt))
            } else {
                val config=ViewConfiguration.get(view.context)
                val px=if(dx!=0.0 || dy!=0.0) -dx else -h*config.scaledHorizontalScrollFactor
                val py=if(dx!=0.0 || dy!=0.0) -dy else v*config.scaledVerticalScrollFactor
                if (stream.control) {
                    val scale=(stream.info?.window?.height?.takeIf{it>0}?.div(r.h) ?:
                        (1.0/view.resources.displayMetrics.density)).coerceIn(.15,3.0)
                    wheel.scroll(pos,px*scale,py*scale,flags)
                } else view.transform(r.transform(1.0,pt,pt+Point(px,py)))
            }
            return true
        }
        if (gesture && action!=MotionEvent.ACTION_HOVER_MOVE && action!=MotionEvent.ACTION_BUTTON_PRESS) {
            if (action==MotionEvent.ACTION_UP || action==MotionEvent.ACTION_HOVER_EXIT) gesture=false
            return true
        }
        gesture=false
        if(!stream.control) return false
        if(action!=MotionEvent.ACTION_HOVER_EXIT) view.touch.stopFling()
        when(action) {
            MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> {
                if(action==MotionEvent.ACTION_HOVER_MOVE || pressed) move(pt,flags)
            }
            MotionEvent.ACTION_HOVER_EXIT -> return true
            MotionEvent.ACTION_DOWN -> {
                view.requestFocus()
                arm=if(e.buttonState==0) pt else null
                for(b in mouseButtons) if(bits and b!=0) button(b,true,pt,flags,e.eventTime)
            }
            MotionEvent.ACTION_BUTTON_PRESS, MotionEvent.ACTION_BUTTON_RELEASE -> {
                arm=null
                val b=e.actionButton
                if (b !in mouseButtons) return false
                button(b,action==MotionEvent.ACTION_BUTTON_PRESS,pt,flags,e.eventTime)
            }
            MotionEvent.ACTION_MOVE -> {
                for(b in mouseButtons) if(bits and b!=0) {
                    button(b,true,arm ?: pt,flags,e.eventTime)
                    arm=null
                }
                val from=arm
                if (from!=null && (pt-from).length>=ViewConfiguration.get(view.context).scaledTouchSlop) {
                    arm=null
                    button(primary,true,from,flags,e.downTime)
                }
                if(arm==null) move(pt,flags)
            }
            MotionEvent.ACTION_UP -> {
                arm?.let { button(primary,true,it,flags,e.downTime) }
                arm=null
                for(b in mouseButtons) button(b,false,pt,flags,e.eventTime)
            }
            else -> return false
        }
        return true
    }
}
