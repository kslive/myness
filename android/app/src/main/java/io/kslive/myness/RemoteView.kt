package io.kslive.myness

import android.content.Context
import android.widget.FrameLayout
import android.view.*
import kotlin.math.*

/** The rendering matrix and the inverse input transform always use the same
 * rectangle, including after a fold, rotation, pinch, window resize or split. */
class RemoteView(context: Context, internal val stream: Stream) : FrameLayout(context), SurfaceHolder.Callback {
    internal val canvasView=SurfaceView(context)
    private var frame: VideoSize? = null
    internal var rect: Viewport? = null
        private set
    internal val touch=MacTouch(this)
    internal val pad=Trackpad(this)
    internal var fullscreen=false
    internal val fingerActive get()=touch.pressing || multi || origin!=null
    internal fun interactive(p:Point):Boolean {
        if (fullscreen && p.x>=width-62*density && p.y<62*density) return false
        if (stream.vm.message!=null && p.y>height-76*density && abs(p.x-width/2)<268*density) return false
        return rect?.contains(p)==true
    }
    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        stream.vm.pointers.views.add(this)
    }
    override fun onDetachedFromWindow() {
        stream.vm.pointers.remove(this)
        cancelInput()
        super.onDetachedFromWindow()
    }
    private var origin: Point? = null
    private var last = Point(.5,.5)
    private var held = false
    private var button = 0
    private var clicks = 1
    private var lastTap = 0L
    private var lastPosition = Point(0.0,0.0)
    private var flags = 0
    private var multi = false
    private var consumed = false
    private var simulator = false
    private var center = Point(0.0,0.0)
    private var half = Point(0.0,0.0)
    private var shifted = false
    private val hold = Runnable { startOne() }
    private val density get() = resources.displayMetrics.density
    init {
        canvasView.pivotX=0f
        canvasView.pivotY=0f
        canvasView.holder.addCallback(this)
        addView(canvasView,LayoutParams(LayoutParams.MATCH_PARENT,LayoutParams.MATCH_PARENT))
        isFocusableInTouchMode = true
        isFocusable = true
        contentDescription = stream.target.name
        stream.viewport = this
    }
    fun setFrame(size: VideoSize?) {
        if (frame == size) return
        frame = size
        updateRect()
    }
    private fun updateRect(reset:Boolean=false) {
        val s = frame ?: return
        if (width <= 0 || height <= 0) return
        val old=rect
        val w=width.toDouble()
        val h=height.toDouble()
        if (!reset && old!=null && old.width==w && old.height==h && old.frame==s) return
        // Decoder resolution changes should neither release a held button nor
        // move the scene under a finger. A real layout/orientation change can.
        if (reset || old!=null && (old.width!=w || old.height!=h ||
                abs((old.frame.width.toDouble()/old.frame.height)/(s.width.toDouble()/s.height)-1)>.02)) cancelInput()
        transform(if (reset || old==null) Viewport(w,h,s) else old.reframe(w,h,s))
    }
    override fun onSizeChanged(w:Int,h:Int,oldw:Int,oldh:Int) {
        super.onSizeChanged(w,h,oldw,oldh)
        updateRect()
    }
    internal fun transform(r: Viewport) {
        rect = r
        stream.zoom = r.zoom.toFloat()
        // SurfaceFlinger places this independent video layer. Keep the parent
        // fixed for gestures. Clip in the child's pre-transform coordinates.
        canvasView.apply {
            val sx=(r.w/r.width).toFloat()
            val sy=(r.h/r.height).toFloat()
            scaleX=sx
            scaleY=sy
            translationX=r.x.toFloat()
            translationY=r.y.toFloat()
            clipBounds=if(r.zoom<=1.0) null else android.graphics.Rect(
                max(0,(-r.x/sx).toInt()), max(0,(-r.y/sy).toInt()),
                min(width,ceil((r.width-r.x)/sx).toInt()), min(height,ceil((r.height-r.y)/sy).toInt()))
        }
    }
    fun zoom(factor: Double) { rect?.let { transform(it.transform(factor)) } }
    fun fit() { updateRect(true) }
    override fun surfaceCreated(holder:SurfaceHolder) {
        stream.attach(holder.surface)
        updateRect()
    }
    override fun surfaceChanged(holder:SurfaceHolder,format:Int,width:Int,height:Int) {
        updateRect()
    }
    override fun surfaceDestroyed(holder:SurfaceHolder) {
        if (stream.viewport === this) stream.attach(null)
        // The holder, not the decoder client, owns this Surface.
    }
    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (!hasWindowFocus) cancelInput()
    }
    override fun onFocusChanged(gain: Boolean, direction: Int, previous: android.graphics.Rect?) {
        super.onFocusChanged(gain,direction,previous)
        if (!gain) cancelInput()
    }
    override fun dispatchKeyEvent(event: KeyEvent) =
        stream.physical(event) || super.dispatchKeyEvent(event)
    private fun pos(e: MotionEvent, index: Int = 0) = Point(e.getX(index).toDouble(),e.getY(index).toDouble())
    override fun onHoverEvent(event: MotionEvent):Boolean =
        (event.pointingDevice() && pad.handle(event,pos(event))) || super.onHoverEvent(event)
    override fun onGenericMotionEvent(e: MotionEvent):Boolean =
        (e.pointingDevice() && pad.handle(e,pos(e))) || super.onGenericMotionEvent(e)

    private fun move(point: Point, delay: Int = 0) {
        last = point
        stream.event(0,point,flags=flags,n=if (held) clicks else 0,delay=delay)
    }
    private fun down(point: Point) {
        last = point
        held = true
        stream.event(1,point,button,flags,n=clicks)
    }
    private fun startOne() {
        val first = origin ?: return
        if (!stream.control || held || multi || consumed) return
        val r = rect ?: return
        down(r.normalized(first))
    }
    private fun shift(translate: Boolean) {
        if (translate == shifted) return
        shifted = translate
        flags = if (translate) OPTION or SHIFT else OPTION
        stream.event(6,last,56,flags,n=if(translate)1 else 0)
    }
    private fun end() {
        removeCallbacks(hold)
        if (held) stream.event(2,last,button,flags,n=clicks)
        if (simulator) {
            shift(false)
            stream.event(6,last,58,0)
        }
        held = false
        origin = null
        flags = 0
        simulator = false
        multi = false
    }
    fun cancelInput() {
        removeCallbacks(hold)
        if (held || simulator || isFocused || pad.pressed || touch.pressing) stream.event(7)
        touch.reset()
        pad.reset()
        parent?.requestDisallowInterceptTouchEvent(false)
        held=false; simulator=false; multi=false; shifted=false; consumed=false
        origin=null; flags=0; lastTap=0L
    }
    private fun startTwo(a: Point, b: Point, r: Viewport) {
        end()
        multi = true
        lastTap = 0L
        center = (a+b)*.5
        half = a-center
        simulator = stream.control && stream.simulatorGestures &&
            stream.target.window?.app == SIM && r.contains(a) && r.contains(b)
        if (simulator) {
            // Simulator latches separation under Option. Shift moves the origin
            // of both contacts. Delays go to the writer, never the main thread.
            val toolbar = min(.085,.036*max(1.0,r.w/r.h))
            val anchor = Point(.5,.5+toolbar)
            val initial = anchor + Point(half.x/r.w,half.y/r.h)
            move(initial)
            flags=OPTION
            stream.event(6,initial,58,flags,n=1)
            move(initial,16); move(initial,16)
            val start = r.normalized(a)
            if ((r.normalized(center)-anchor).length > .001) {
                shift(true)
                move(start,16); move(start,17)
                shift(false)
            }
            move(start,12)
            clicks=1; button=0
            down(start)
        }
    }
    private fun moveTwo(a: Point, b: Point, r: Viewport) {
        val next = (a+b)*.5
        val span = a-next
        if (simulator) {
            if ((center-next).length > 1.2) {
                shift(true)
                move(r.normalized(next+half))
                center = next
            }
            if ((half-span).length > 1.2) {
                shift(false)
                move(r.normalized(center+span))
                half = span
            }
            return
        }
        val ratio = if (half.length > 1) span.length / half.length else 1.0
        val delta = next - center
        if (r.zoom > 1.001 || abs(half.length-span.length) > 2.4*density ||
            !stream.control || stream.target.window?.device == true) {
            transform(r.transform(ratio,center,next))
        } else {
            val dy = (delta.y/density*1.6).roundToInt()
            val dx = (delta.x/density*1.6).roundToInt()
            if (dx != 0 || dy != 0) stream.event(3,r.normalized(center),n=dy,z=dx)
            if (abs(half.length-span.length) <= 2.4*density) {
                center = next
                return
            }
        }
        half = span
        center = next
    }
    override fun onTouchEvent(e: MotionEvent): Boolean {
        val r = rect ?: return false
        if (!stream.ready) return false
        val a = pos(e)
        if(e.pointingDevice()) return pad.handle(e,a)
        if(pad.pressed) return true
        if(e.actionMasked==MotionEvent.ACTION_DOWN) {
            if(!interactive(a)) return false
            requestFocus()
            parent?.requestDisallowInterceptTouchEvent(true)
        }
        if(e.actionMasked==MotionEvent.ACTION_UP || e.actionMasked==MotionEvent.ACTION_CANCEL)
            parent?.requestDisallowInterceptTouchEvent(false)
        if (stream.target.window?.device!=true && (e.getToolType(0)==MotionEvent.TOOL_TYPE_FINGER || touch.pressing ||
                e.getToolType(0)==MotionEvent.TOOL_TYPE_UNKNOWN)) {
            return touch.touch(e,r)
        }
        when(e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                consumed=false
                flags=modifiers(e.metaState)
                origin=a
                val nextButton = when {
                    e.buttonState and MotionEvent.BUTTON_SECONDARY != 0 -> 1
                    e.buttonState and MotionEvent.BUTTON_TERTIARY != 0 -> 2
                    else -> 0
                }
                clicks = if (button == nextButton && e.eventTime-lastTap in 1..395 &&
                    (a-lastPosition).length < 8*density) (clicks+1).coerceAtMost(3) else 1
                lastTap = e.eventTime; lastPosition=a; button=nextButton
                if (e.getToolType(0)==MotionEvent.TOOL_TYPE_FINGER)
                    postDelayed(hold,30) else startOne()
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                if (e.pointerCount == 2 && !consumed) startTwo(a,pos(e,1),r)
                else { end(); consumed=true }
            }
            MotionEvent.ACTION_MOVE -> if (!consumed) {
                if (multi && e.pointerCount >= 2) moveTwo(a,pos(e,1),r)
                else if (origin != null) {
                    if ((a-origin!!).length > 3*density) startOne()
                    if (held && (a-Point(r.x+last.x*r.w,r.y+last.y*r.h)).length > .7) move(r.normalized(a))
                }
            }
            MotionEvent.ACTION_POINTER_UP -> {
                if (!consumed && multi && e.pointerCount >= 2) moveTwo(a,pos(e,1),r)
                end(); consumed=true
            }
            MotionEvent.ACTION_UP -> {
                if (!consumed && !multi && origin!=null) {
                    startOne()
                    if (held && (a-origin!!).length > 2*density) move(r.normalized(a))
                }
                end()
                parent?.requestDisallowInterceptTouchEvent(false)
            }
            MotionEvent.ACTION_CANCEL -> cancelInput()
        }
        return true
    }
}
