package io.kslive.myness

import android.graphics.Bitmap
import android.os.Build
import android.os.SystemClock
import android.view.*
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test

class GestureTest {
    private fun session(block:(ActivityScenario<MainActivity>,String)->Unit) {
        val args=InstrumentationRegistry.getArguments()
        val pin=args.getString("fixture").orEmpty()
        val port=args.getString("port")?.toIntOrNull() ?: 0
        assumeTrue(Build.HARDWARE.contains("ranchu") && pin.length==20 && port in 1024..65535)
        val ctx=InstrumentationRegistry.getInstrumentation().targetContext
        val vault=Vault(ctx)
        val link=NativeLink{true}
        val key=vault.identity { link.generate() }
        val handle=link.create()
        val public=try {
            val result=link.connect(handle,key,"10.0.2.2",port,pin,"")
            assertEquals("2.2.4 (QA)",link.read(handle).json().getString("version"))
            result
        } finally { key.fill(0); link.close(handle) }
        assertEquals(pin,publicId(public))
        val old=vault.peers()
        val prior=vault.selected
        check(old.none{it.id==pin})
        try {
            vault.save(listOf(Peer(pin,"Mac Test","book",public)))
            vault.remember(Endpoint(pin,"book","10.0.2.2",port))
            vault.selected=pin
            ActivityScenario.launch(MainActivity::class.java).use { a ->
                wait(a,"library"){ it.connected(pin) && it.current?.windows?.isNotEmpty()==true }
                a.onActivity { it.model.openWindow(pin,null) }
                wait(a,"desktop") { it.pointers.views.singleOrNull()?.let { v ->
                    v.stream.ready && v.rect!=null && v.stream.control && v.hasWindowFocus()
                }==true }
                block(a,pin)
            }
        } finally {
            vault.clearMac(pin); vault.save(old); vault.selected=prior
        }
    }
    private fun wait(a:ActivityScenario<MainActivity>,label:String,predicate:(MynessState)->Boolean) {
        val time=SystemClock.elapsedRealtime()
        var ok=false
        while (!ok && SystemClock.elapsedRealtime()-time<22000) {
            a.onActivity{ok=predicate(it.model)}
            if (!ok) SystemClock.sleep(70)
        }
        assertTrue(label,ok)
    }
    private fun exercise(activity:MainActivity) {
        val v=activity.model.pointers.views.single()
        val c=v.rect!!.center
        val loc=IntArray(2)
        v.getLocationOnScreen(loc)
        val x=loc[0]+c.x.toFloat()
        val y=loc[1]+c.y.toFloat()
        var time=SystemClock.uptimeMillis()-8000
        var began=time
        fun dispatch(action:Int, dx:Float=0f, dy:Float=0f, mouse:Boolean=false,button:Int=0,
                     axis:Int=0,value:Float=0f,second:Float?=null,advance:Int=20, tool:Int=0) {
            time+=advance
            if (action==MotionEvent.ACTION_DOWN) began=time
            val n=if(second==null) 1 else 2
            val e=MotionEvent.obtain(began,time,action,n,
                Array(n){idx->MotionEvent.PointerProperties().apply {
                    id=idx; toolType=if(tool!=0) tool else if(mouse) MotionEvent.TOOL_TYPE_MOUSE else MotionEvent.TOOL_TYPE_FINGER
                }},
                Array(n){idx->MotionEvent.PointerCoords().also {
                    it.x=x+if(idx==0) dx else second!!
                    it.y=y+dy
                    it.pressure=1f
                    if (axis!=0) it.setAxisValue(axis,value)
                }},0,button,1f,1f,0,0,if(mouse) InputDevice.SOURCE_MOUSE else InputDevice.SOURCE_TOUCHSCREEN,0)
            try {
                if (action in listOf(7,8,9,10,11,12))
                    assertTrue("generic $action", activity.dispatchGenericMotionEvent(e))
                else assertTrue("touch $action",activity.dispatchTouchEvent(e))
            } finally { e.recycle() }
        }
        dispatch(7,mouse=true)
        dispatch(0,mouse=true,button=1)
        dispatch(2,dx=95f,mouse=true,button=1)
        dispatch(1,dx=95f,mouse=true)
        dispatch(0,mouse=true,button=2)
        dispatch(1,mouse=true)
        dispatch(8,mouse=true,axis=MotionEvent.AXIS_VSCROLL,value=.8f)
        dispatch(8,mouse=true,axis=MotionEvent.AXIS_HSCROLL,value=-.8f)
        dispatch(0,mouse=true,tool=MotionEvent.TOOL_TYPE_FINGER)
        dispatch(2,mouse=true,axis=51,value=45f,tool=MotionEvent.TOOL_TYPE_FINGER)
        dispatch(1,mouse=true,tool=MotionEvent.TOOL_TYPE_FINGER)
        dispatch(0,mouse=true)
        dispatch(2,mouse=true,axis=52,value=1.5f)
        dispatch(1,mouse=true)
        assertEquals(1.5f,v.stream.zoom,.01f)
        assertFalse(v.pad.active)
        v.fit()
        dispatch(0,advance=450)
        dispatch(2,dy=-90f)
        dispatch(1,dy=-100f)
        dispatch(0,advance=450)
        dispatch(2,dx=75f,advance=490)
        dispatch(1,dx=95f)
        dispatch(0,advance=450)
        dispatch(1)
        dispatch(0,advance=450)
        dispatch(261,second=80f)
        dispatch(262,second=80f)
        dispatch(1)
        dispatch(0,dx=-100f,advance=450)
        dispatch(261,dx=-100f,second=100f)
        dispatch(2,dx=-160f,second=160f)
        dispatch(262,dx=-160f,second=160f)
        dispatch(1,dx=-160f)
        assertEquals(1.6f,v.stream.zoom,.01f)
        v.fit()
        dispatch(0,advance=450)
        dispatch(261,second=120f)
        dispatch(2,dy=60f,second=120f)
        dispatch(262,dy=60f,second=120f,advance=110)
        dispatch(1,dy=60f)
        assertEquals(1f,v.stream.zoom,0f)
        dispatch(0,mouse=true,button=1)
        dispatch(3,mouse=true)
        assertFalse(v.pad.active)
    }
    @Test fun pointer()=session { a,pin ->
        a.onActivity { exercise(it) }
        SystemClock.sleep(450)
        a.onActivity { it.model.apply {
            val target=current!!.windows.first{w->w.app=="com.apple.Safari"}
            remove(targets.single())
            openWindow(pin,target)
        }}
        wait(a,"window") { it.pointers.views.singleOrNull()?.let { v->
            v.stream.ready && v.rect!=null && v.stream.target.window?.app=="com.apple.Safari"
        }==true }
        a.onActivity { exercise(it) }
        SystemClock.sleep(500)
    }

    // With QA_FEEDBACK enabled, each press changes a centre marker on the Mac.
    // Sample the complete composited emulator frame for both rendering paths.
    // The reported interval includes the screenshot readback. Never save pixels.
    @Test fun tapResponse()=session { a,_ ->
        val ui=InstrumentationRegistry.getInstrumentation().uiAutomation
        fun centreIsBright():Boolean {
            val image=checkNotNull(ui.takeScreenshot())
            return try { (image.getPixel(image.width/2,image.height/2) and 255)>140 }
                finally { image.recycle() }
        }
        SystemClock.sleep(1200)
        var bright=centreIsBright()
        assertFalse(bright)
        val times=ArrayList<Int>()
        repeat(24) { i ->
            SystemClock.sleep(310+(i*13)%47L)
            var began=0L
            a.onActivity { activity ->
                val window=activity.window.decorView
                val time=SystemClock.uptimeMillis()
                began=System.nanoTime()
                for(action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                    val event=MotionEvent.obtain(time,time,action,window.width*.5f,window.height*.5f,0)
                    event.source=InputDevice.SOURCE_TOUCHSCREEN
                    try { assertTrue(activity.dispatchTouchEvent(event)) } finally { event.recycle() }
                }
            }
            while(centreIsBright()==bright) {
                check(System.nanoTime()-began<1_500_000_000L) { "No input response after tap $i" }
            }
            times+=((System.nanoTime()-began)/1_000_000L).toInt()
            bright=!bright
        }
        times.sort()
        android.util.Log.i("MynessMotion","pressToReadbackMs=$times median=${(times[11]+times[12])/2.0} p95=${times[22]}")
    }

    // Keep the UI untouched while the Android compositor collects TimeStats.
    @Test fun sustainedMotion()=session { a,_ ->
        SystemClock.sleep(11500)
        a.onActivity {
            val stream=it.model.pointers.views.single().stream
            assertTrue(stream.ready && stream.fps>0)
            android.util.Log.i("MynessMotion","size=${stream.info?.size} RTT=${stream.ping} appFps=${stream.fps}")
        }
    }

    @Test fun multi()=session { a,pin ->
        fun assertVideos(count:Int) = wait(a,"$count active panes") {
            val views=it.pointers.views
            views.size==count && views.all { v ->
                v.stream.ready && v.stream.fps>0 && v.rect!=null && v.canvasView.holder.surface.isValid
            }
        }
        a.onActivity { it.model.run {
            choosing=true
            openWindow(pin,current!!.devices.first { it.app==EMULATOR })
        } }
        assertVideos(2)
        a.onActivity { it.model.run {
            val desktop=pointers.views.first { v -> v.stream.target.window==null }
            desktop.zoom(1.6)
            assertTrue(pointers.views.any { v -> v.stream.info?.size?.hevc==false })
            assertTrue(pointers.views.any { v -> v.stream.info?.size?.hevc==true })
        } }
        SystemClock.sleep(2500)
        a.onActivity { it.model.run {
            choosing=true
            openWindow(pin,current!!.devices.first { it.app==SIM })
        } }
        assertVideos(3)
        SystemClock.sleep(2500)
        a.onActivity { it.model.run { remove(targets[2]);remove(targets.first()) } }
        assertVideos(1)
        a.moveToState(androidx.lifecycle.Lifecycle.State.CREATED)
        a.moveToState(androidx.lifecycle.Lifecycle.State.RESUMED)
        assertVideos(1)
        a.onActivity {
            val v=it.model.pointers.views.single()
            assertEquals(EMULATOR,v.stream.target.window?.app)
            assertTrue(v.stream.control)
        }
    }

    // Each frame carries the Android receive timestamp (not the host's clock).
    // Only read the timestamp here. Synchronous bitmap copies distort this measurement.
    @Test fun motion()=session { a,_ ->
        val ages=ArrayList<Int>()
        val gaps=ArrayList<Int>()
        var last=0L
        var sampleStart=0L
        var peak=0
        var slow=0
        SystemClock.sleep(1300)
        a.onActivity { activity ->
            val v=activity.model.pointers.views.single()
            sampleStart=System.nanoTime()
            v.stream.meter!!.observer={ stamp,now ->
                val age=(now-stamp)/1_000_000L
                if(age in 0..2000) ages+=age.toInt()
                if(last!=0L) {
                    val gap=((now-last+500000L)/1_000_000L).toInt()
                    gaps+=gap
                    if(gap>50) slow++
                    peak=maxOf(peak,gap)
                }
                last=now
            }
        }
        SystemClock.sleep(9000)
        var details=""
        var elapsed=0L
        a.onActivity { activity ->
            val v=activity.model.pointers.views.single()
            v.stream.meter?.let { synchronized(it) { it.observer=null } }
            elapsed=System.nanoTime()-sampleStart
            val stream=v.stream
            details="${stream.info?.size} RTT=${stream.ping} source=${stream.sourceFps} appFps=${stream.fps} hw=${stream.hardwareDecoder}"
        }
        fun pct(series:List<Int>,p:Int) = series.sorted().getOrNull(series.size*p/100) ?: -1
        val rate=((1+gaps.size)*1e10/elapsed).toInt()/10.0
        val result="$details output=$rate samples=${ages.size} ageMs=${pct(ages,50)}/${pct(ages,95)} intervalMs=${pct(gaps,50)}/${pct(gaps,95)} max=$peak slow=$slow"
        android.util.Log.i("MynessMotion",result)
        assertTrue(result,gaps.size>90 && ages.size>90)
    }

    @Test fun video()=session { a,_ ->
        var samples=0
        var black=0
        var run=0
        var longBlack=0
        var notReady=0
        var resizes=0
        val bitmap=Bitmap.createBitmap(32,20,Bitmap.Config.ARGB_8888)
        lateinit var v:RemoteView
        lateinit var size:VideoSize
        a.onActivity { activity ->
            v=activity.model.pointers.views.single()
            v.zoom(1.33)
            size=v.stream.info!!.size
        }
        val handler=android.os.Handler(android.os.Looper.getMainLooper())
        SystemClock.sleep(300)
        val start=SystemClock.elapsedRealtime()
        while(SystemClock.elapsedRealtime()-start<18_000) {
            val latch=java.util.concurrent.CountDownLatch(1)
            var ok=false
            PixelCopy.request(v.canvasView,bitmap,{ code ->
                ok=code==PixelCopy.SUCCESS
                latch.countDown()
            },handler)
            check(latch.await(2,java.util.concurrent.TimeUnit.SECONDS))
            if(ok) {
                samples++
                var dark=true
                loop@for (x in 2..29 step 4) for (y in 2..17 step 2) {
                    if ((bitmap.getPixel(x,y) and 255)>15) {dark=false;break@loop}
                }
                if (dark) run++ else {
                    if (run in 1..4) black+=run else longBlack+=run
                    run=0
                }
                a.onActivity {
                    if (!v.stream.ready || v.stream.zoom<1.3f) notReady++
                    v.stream.info?.size?.let {if(size!=it) {size=it;resizes++}}
                }
            }
            SystemClock.sleep(10)
        }
        bitmap.recycle()
        val result="frames=$samples flashes=$black sustained=$longBlack resets=$notReady formats=$resizes"
        android.util.Log.i("MynessQA",result)
        assertTrue(result,samples>180 && black==0 && longBlack>=8 && notReady==0 && resizes>=5)
    }
}
