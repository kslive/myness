package io.kslive.myness

import android.content.ContentValues
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.MediaStore
import android.view.View
import android.view.ViewGroup
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test

class PlaybackTest {
    private fun videos(view: View): List<Stream> = when(view) {
        is RemoteView -> listOf(view.stream)
        is ViewGroup -> (0 until view.childCount).flatMap { videos(view.getChildAt(it)) }
        else -> emptyList()
    }
    private fun waitFor(a: ActivityScenario<MainActivity>, stage: String, test: (MynessState, List<Stream>) -> Boolean) {
        var complete=false
        val until = SystemClock.elapsedRealtime()+35000
        while(!complete && SystemClock.elapsedRealtime()<until) {
            a.onActivity { complete=test(it.model,videos(it.window.decorView)) }
            if (!complete) SystemClock.sleep(130)
        }
        assertTrue(stage,complete)
    }
    @Test fun browsePlayAndReturn() {
        val args=InstrumentationRegistry.getArguments()
        val pin=args.getString("fixture").orEmpty()
        assumeTrue(Build.HARDWARE.contains("ranchu") && pin.length==20 && args.getString("lan")=="true")
        val inst=InstrumentationRegistry.getInstrumentation()
        val context=inst.targetContext
        val vault=Vault(context)
        // Establish the synthetic pin via the loopback transport independently
        // before letting discovery supply an address for tests with input.
        val native=NativeLink { true }
        val raw=vault.identity { native.generate() }
        val h=native.create()
        val public=try {
            val result=native.connect(h,raw,"127.0.0.1",37733,pin,"")
            assertEquals("2.2.4 (QA)",native.read(h).json().getString("version"))
            result
        } finally { raw.fill(0); native.close(h) }
        val prior=vault.peers()
        val selection=vault.selected
        val stored=vault.list("recent.$pin")
        var uri:Uri?=null
        try {
            vault.save(listOf(Peer(pin,"MacBook","book",public)))
            vault.selected=pin
            ActivityScenario.launch(MainActivity::class.java).use { a ->
                waitFor(a,"NSD and encrypted catalog") { vm,_ -> vm.current?.devices?.size==3 && vm.connected(pin) }
                a.onActivity { it.model.run { openWindow(pin,current!!.devices.first { it.app==SIM }) } }
                waitFor(a,"HEVC playback") { _,v -> v.singleOrNull()?.let { it.ready && it.info?.size?.hevc==true && it.fps>0 }==true }
                a.onActivity {
                    val viewer=videos(it.window.decorView).single()
                    viewer.toggleAudio()
                    viewer.viewport!!.zoom(1.25)
                    viewer.type("Пример 🛶")
                    viewer.press(36)
                    viewer.quality(1)
                }
                waitFor(a,"audio and scale") { _,v -> v.singleOrNull()?.let { it.audio && it.zoom>1f && it.ping>=0 }==true }
                a.onActivity { it.model.run { choosing=true; openWindow(pin,current!!.devices.single { it.app==EMULATOR }) } }
                waitFor(a,"both codecs") { _,v -> v.size==2 && v.all { it.ready && it.fps>0 } && v.any{it.info?.size?.hevc==false} }
                a.onActivity { it.model.run { choosing=true; openWindow(pin,current!!.devices.last { it.app==SIM }) } }
                waitFor(a,"three simultaneous") { _,v -> v.size==3 && v.all { it.ready && it.fps>0 } }
                a.onActivity { it.model.run { remove(targets[2]);remove(targets.first()) } }
                waitFor(a,"the remaining pane") { _,v -> v.size==1 && v.single().ready && v.single().target.window?.app==EMULATOR }
                a.moveToState(Lifecycle.State.CREATED)
                a.moveToState(Lifecycle.State.RESUMED)
                waitFor(a,"same window after foreground") { vm,v ->
                    vm.connected(pin) && v.singleOrNull()?.let { it.ready && it.target.window?.app==EMULATOR && it.fps>0 }==true
                }
                if (Build.VERSION.SDK_INT>=29) {
                    val resolver=context.contentResolver
                    val input=checkNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI,ContentValues().apply {
                        put(MediaStore.MediaColumns.DISPLAY_NAME,"Myness-QA-${System.nanoTime()}.bin")
                        put(MediaStore.MediaColumns.MIME_TYPE,"application/octet-stream")
                    }))
                    uri=input
                    resolver.openOutputStream(input)!!.use { it.write(ByteArray(256*1024+15){i->i.toByte()}) }
                    a.onActivity { videos(it.window.decorView).single().upload(input) }
                    waitFor(a,"file upload") { vm,v ->
                        val finished=v.singleOrNull()?.transfer?.busy==false
                        check(!finished || vm.message==null || vm.message!!.contains("Myness Files")) {
                            "Upload failed: ${vm.message}"
                        }
                        finished && vm.message?.contains("Myness Files")==true
                    }
                }
            }
        } finally {
            uri?.let { context.contentResolver.delete(it,null,null) }
            vault.save(prior)
            vault.selected=selection
            vault.list("recent.$pin",stored)
        }
    }
}
