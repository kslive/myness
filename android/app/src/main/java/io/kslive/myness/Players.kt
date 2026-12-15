package io.kslive.myness

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.*
import android.app.Activity
import android.content.ClipboardManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.layout.Layout
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import kotlin.math.roundToInt

// Keep the first view and decoder mounted when a tablet changes orientation.
@Composable
fun Players(vm: MynessState) {
    var full by remember { mutableStateOf<Target?>(null) }
    val targets = vm.targets
    val focused = full?.takeIf { it in targets }
    val visible = if (focused == null) targets else listOf(focused)
    val context = LocalContext.current
    val view = LocalView.current
    DisposableEffect(focused) {
        val window = (context as? Activity)?.window
        val system = window?.let { WindowCompat.getInsetsController(it,view) }
        if (focused != null) {
            system?.systemBarsBehavior=WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            system?.hide(WindowInsetsCompat.Type.systemBars())
        }
        onDispose { if (focused != null) system?.show(WindowInsetsCompat.Type.systemBars()) }
    }
    BackHandler { if (focused!=null) full=null else targets.lastOrNull()?.let(vm::remove) }
    Layout(modifier=Modifier.fillMaxSize().background(Rule),content={
        for (t in visible) key(t) {
            val stream=remember(t) { Stream(vm,t) }
            val owner=LocalLifecycleOwner.current
            val endpoint=vm.endpoints[t.peerId]
            LaunchedEffect(endpoint) { stream.find(endpoint) }
            DisposableEffect(owner,stream) {
                val observer=LifecycleEventObserver { _, e ->
                    when (e) {
                        Lifecycle.Event.ON_START -> stream.resume()
                        Lifecycle.Event.ON_STOP -> stream.pause()
                        else -> Unit
                    }
                }
                owner.lifecycle.addObserver(observer)
                onDispose { owner.lifecycle.removeObserver(observer); stream.close() }
            }
            Pane(stream,focused==t,{full=if(focused==null)t else null},{full=null;vm.remove(t)})
        }
    }) { panes, c ->
        val w = c.maxWidth
        val h = c.maxHeight
        val count = panes.size.coerceAtLeast(1)
        val split = count > 1
        val side = w >= h
        val paneWidth = if (split && side) ((w-count+1)/count).coerceAtLeast(1) else w
        val paneHeight = if (split && !side) ((h-count+1)/count).coerceAtLeast(1) else h
        val measured = panes.map { it.measure(Constraints.fixed(paneWidth,paneHeight)) }
        layout(w,h) {
            measured.forEachIndexed { index,item ->
                item.place(if (side) index*(paneWidth+1) else 0,if (side) 0 else index*(paneHeight+1))
            }
        }
    }
}

@Composable
private fun Pane(s: Stream, fullscreen: Boolean, toggle: () -> Unit, exit: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    var quality by remember { mutableStateOf(false) }
    var keyboard by remember { mutableStateOf(false) }
    val vm=s.vm
    val t=s.target
    val transfer=s.transfer
    val upload=rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()){ it?.let(s::upload) }
    val save=rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream"),
        onResult=transfer::save)
    LaunchedEffect(transfer.export) { transfer.export?.let { save.launch(it.name) } }
    BackHandler(keyboard) { keyboard=false }
    BoxWithConstraints(Modifier.fillMaxSize().background(Sidebar)) {
        val pane = maxWidth
        val compact = pane < 480.dp
        val short = maxHeight < 420.dp
        Column(Modifier.fillMaxSize()) {
            if (!fullscreen) {
                Row(Modifier.fillMaxWidth().height(if(short)48.dp else 61.dp).padding(horizontal=6.dp),
                    verticalAlignment=Alignment.CenterVertically) {
                    val single = vm.targets.size == 1
                    GlyphButton(if(single)"back" else "close",if(single)"В библиотеку" else "Завершить просмотр",action=exit)
                    Spacer(Modifier.width(5.dp))
                    Column(Modifier.weight(1f),verticalArrangement=Arrangement.spacedBy(2.dp)) {
                        Label(t.name,15,Ink,FontWeight.SemiBold)
                        if (!short) Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(6.dp)) {
                            Dot(if(s.ready) Mint else if (s.error!=null) Danger else Hint,6)
                            Label(vm.name(t.peerId)+if (s.ready && !s.control)" · Просмотр" else "",12,Soft)
                        }
                    }
                    if (vm.targets.size < 3 && pane >= 330.dp)
                        GlyphButton("split",if(single)"Второе окно" else "Третье окно") { vm.query=""; vm.choosing=true }
                    GlyphButton("expand","На весь экран",action=toggle)
                    GlyphButton("more","Действия с окном"){menu=true}
                }
                HorizontalDivider(color=Rule)
            }
            Box(Modifier.fillMaxWidth().weight(1f).background(Color.Black).clipToBounds(),
                contentAlignment=Alignment.Center) {
                AndroidView(factory={ RemoteView(it,s) },update={ viewer ->
                    viewer.fullscreen=fullscreen
                    viewer.setFrame(s.info?.size)
                    viewer.keepScreenOn=s.ready
                },modifier=Modifier.fillMaxSize())
                if (!s.ready) Column(Modifier.fillMaxSize().background(Base).verticalScroll(rememberScrollState())
                    .padding(18.dp),horizontalAlignment=Alignment.CenterHorizontally,
                    verticalArrangement=Arrangement.Center) {
                    if (s.error == null) {
                        CircularProgressIndicator(Modifier.size(27.dp),color=Lilac,strokeWidth=2.dp)
                        Spacer(Modifier.height(15.dp))
                        Label(if(s.canFind)"Подключаюсь…" else "Ищу Mac в сети…",15,Soft)
                        if (!s.canFind) TextButton(onClick=s::reconnect) { Text("Обновить список") }
                    } else {
                        Symbol("warning",Danger,28)
                        Spacer(Modifier.height(14.dp))
                        Label("Сеанс прерван",17,Ink,FontWeight.SemiBold)
                        Text(s.error.orEmpty(),fontSize=14.sp,color=Soft,textAlign=TextAlign.Center,
                            modifier=Modifier.padding(vertical=12.dp).widthIn(max=360.dp))
                        Action("Повторить",icon="refresh",click=s::reconnect)
                    }
                }
                transfer.status?.let {
                    Label(it,13,Ink,mod=Modifier.align(Alignment.TopCenter).padding(10.dp)
                        .plate(Color(0xe425252e),11).padding(horizontal=15.dp,vertical=9.dp))
                }
                if (fullscreen) {
                    Box(Modifier.align(Alignment.TopEnd).padding(12.dp).plate(Color(0xbf15151c),13)) {
                        GlyphButton("expand","Выйти из полноэкранного режима",Ink,action=toggle)
                    }
                }
            }
            if (!fullscreen) {
                HorizontalDivider(color=Rule)
                Row(Modifier.fillMaxWidth().height(if(short)47.dp else 57.dp).padding(horizontal=6.dp),
                    verticalAlignment=Alignment.CenterVertically) {
                    if (pane>=252.dp) GlyphButton("keyboard","Клавиатура",active=keyboard){
                        if (s.ready && s.control) keyboard=!keyboard else s.message("Нужен Универсальный доступ на Маке")
                    }
                    if (pane>=310.dp)
                        GlyphButton(if(s.audio)"sound" else "mute",if(s.audio)"Выключить звук" else "Включить звук",
                            active=s.audio,action=s::toggleAudio)
                    if (t.window?.app == SIM && pane>=394.dp)
                        GlyphButton("touch","Жесты симулятора",active=s.simulatorGestures) {
                            s.simulatorGestures=!s.simulatorGestures
                            s.message(if(s.simulatorGestures)"Два пальца управляют iOS Simulator" else
                                "Два пальца увеличивают и двигают картинку")
                        }
                    Spacer(Modifier.weight(1f))
                    if (pane >= 340.dp) GlyphButton("minus","Уменьшить",box=40){s.viewport?.zoom(.8)}
                    Box(Modifier.clip(shape(9)).clickable {s.viewport?.fit()}.width(57.dp).height(40.dp),contentAlignment=Alignment.Center) {
                        Label("${(s.zoom*100).roundToInt()}%",13,if(s.zoom>1f)Lilac else Soft)
                    }
                    if (pane>=284.dp) GlyphButton("plus","Увеличить",box=40){s.viewport?.zoom(1.25)}
                    Spacer(Modifier.weight(1f))
                    Row(Modifier.clip(shape(11)).clickable{quality=true}.padding(horizontal=9.dp,vertical=12.dp),
                        verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(6.dp)) {
                        Symbol("signal",if(!s.ready)Hint else if(s.ping>100)Danger else Mint,17)
                        if (!compact || pane>=360.dp)
                            Label(if(s.ping>=0)"${s.ping} мс" else "Видео",13,Soft)
                        if (pane>=584.dp) Label("· ${s.fps} к/с",13,Soft)
                        Symbol("up",Hint,14)
                    }
                }
                if (keyboard) KeyboardBar(s) { keyboard=false }
            }
        }
    }
    if (menu) PaneMenu(s,{menu=false},{menu=false;quality=true},{
        menu=false; upload.launch(arrayOf("*/*"))
    })
    if (quality) QualityPanel(s) { quality=false }
    transfer.offer?.let { request ->
        Panel("Получить файл?",{transfer.offer=null}) {
            Label(request.name,15,Ink,FontWeight.SemiBold,lines=3)
            Label("${android.text.format.Formatter.formatFileSize(LocalContext.current,request.size)} · ${vm.name(t.peerId)}",13,Soft)
            Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.End) {
                TextButton(onClick={transfer.offer=null}) { Text("Отмена",color=Soft) }
                Action("Получить") { transfer.receive(s::send) }
            }
        }
    }
}
