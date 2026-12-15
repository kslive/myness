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
import android.os.Bundle
import android.os.Build
import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.activity.SystemBarStyle
import androidx.compose.runtime.saveable.rememberSaveable
import kotlinx.coroutines.delay

class MainActivity : ComponentActivity() {
    internal val model by viewModels<MynessState>()
    override fun dispatchGenericMotionEvent(e:android.view.MotionEvent) =
        (started && allowed && model.pointers.dispatch(e)) || super.dispatchGenericMotionEvent(e)
    override fun dispatchTouchEvent(e:android.view.MotionEvent) =
        (started && allowed && model.pointers.dispatch(e)) || super.dispatchTouchEvent(e)
    private fun permitted() = Build.VERSION.SDK_INT < 37 ||
        checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED
    private var allowed by mutableStateOf(false)
    private var prompted by mutableStateOf(false)
    private var canRequestAgain by mutableStateOf(false)
    private var started = false
    private val requestLan = registerForActivityResult(ActivityResultContracts.RequestPermission()) { checkAccess() }

    private fun checkAccess() {
        allowed = permitted()
        canRequestAgain = Build.VERSION.SDK_INT >= 37 &&
            shouldShowRequestPermissionRationale(Manifest.permission.ACCESS_LOCAL_NETWORK)
        if (allowed && started) model.resume() else if (!allowed) model.pause()
    }
    private fun askForLan() {
        if (Build.VERSION.SDK_INT < 37 || permitted()) { checkAccess(); return }
        prompted = true
        getSharedPreferences("access", MODE_PRIVATE).edit().putBoolean("asked",true).apply()
        requestLan.launch(Manifest.permission.ACCESS_LOCAL_NETWORK)
    }
    private fun showSettings() {
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,Uri.parse("package:$packageName")))
    }
    private val updates by viewModels<io.kslive.updates.Updates>()
    override fun onCreate(savedInstanceState:Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(SystemBarStyle.dark(android.graphics.Color.TRANSPARENT),
            SystemBarStyle.dark(android.graphics.Color.TRANSPARENT))
        allowed = permitted()
        prompted = getSharedPreferences("access", MODE_PRIVATE).getBoolean("asked",false)
        setContent { MaterialTheme(colorScheme=AppScheme) {
            io.kslive.updates.UpdateHost(updates) {
                if (allowed) Myness(model) else {
                    LanPermission(!prompted || canRequestAgain,::askForLan,::showSettings)
                    LaunchedEffect(Unit) { if (!prompted) askForLan() }
                }
            }
        } }
    }
    override fun onStart() { super.onStart(); started = true; checkAccess() }
    override fun onResume() { super.onResume(); checkAccess() }
    override fun onStop() { started = false; if (allowed) model.pause(); super.onStop() }
}

@Composable
private fun LanPermission(retry:Boolean, ask:()->Unit, settings:()->Unit) {
    Box(Modifier.fillMaxSize().background(Base).safeDrawingPadding(),contentAlignment=Alignment.Center) {
        Column(Modifier.widthIn(max=450.dp).fillMaxWidth().verticalScroll(rememberScrollState()).padding(26.dp),
            horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.spacedBy(14.dp)) {
            DeviceArt("book",116)
            Text("Доступ к локальной сети",color=Ink,fontWeight=FontWeight.Bold,
                fontSize=24.sp,lineHeight=29.sp,textAlign=TextAlign.Center)
            Text(if (retry) "Разреши Myness искать Маки поблизости и подключаться к ним по Wi-Fi. Знакомые Маки подключатся автоматически."
                else "Открой «Разрешения» и разреши доступ к локальной сети или устройствам поблизости. Вернись сюда, и Myness начнёт поиск.",
                color=Soft,fontSize=15.sp,lineHeight=22.sp,textAlign=TextAlign.Center)
            if (retry) Action("Разрешить доступ",click=ask)
            if (!retry) Action("Открыть настройки",click=settings)
            else TextButton(onClick=settings) { Text("Настройки приложения",color=Lilac) }
        }
    }
}

@Composable
fun Myness(vm:MynessState) {
    val wide = androidx.compose.ui.platform.LocalConfiguration.current.screenWidthDp >= 800
    Box(Modifier.fillMaxSize().background(Base).safeDrawingPadding()) {
        when {
            vm.targets.isNotEmpty() && !vm.choosing -> Players(vm)
            else -> {
                Column(Modifier.fillMaxSize()) {
                    Top(vm,wide)
                    if(vm.choosing) Row(Modifier.fillMaxWidth().background(Tile).padding(horizontal=16.dp),
                        verticalAlignment=Alignment.CenterVertically) {
                        Label(if(vm.targets.size==1)"Выбери второе окно" else "Выбери третье окно",14,Lilac,mod=Modifier.weight(1f))
                        TextButton(onClick={vm.choosing=false}) { Text("Отмена") }
                    }
                    if(vm.peers.isEmpty()) Start(vm)
                    else Row(Modifier.fillMaxSize()) {
                        if(wide) {
                            MacsRail(vm)
                            VerticalDivider(color=Rule)
                        }
                        Column(Modifier.weight(1f).fillMaxHeight()) {
                            if(!wide) MacStrip(vm)
                            key(vm.selected) { LibraryPane(vm,wide) }
                        }
                    }
                }
                BackHandler(vm.choosing || vm.query.isNotEmpty()) {
                    if(vm.query.isNotEmpty()) vm.query="" else vm.choosing=false
                }
            }
        }
        vm.message?.let { msg ->
            LaunchedEffect(msg){ delay(3900); if(vm.message==msg) vm.message=null }
            Row(Modifier.align(Alignment.BottomCenter).padding(16.dp).widthIn(max=530.dp)
                .plate(Raised,14).clickable { vm.message=null }.padding(15.dp),
                horizontalArrangement=Arrangement.spacedBy(12.dp),verticalAlignment=Alignment.CenterVertically) {
                Label(msg,14,Ink,lines=5,mod=Modifier.weight(1f,false))
                Symbol("close",Soft,14)
            }
        }
        LibraryDialogs(vm)
    }
}
@Composable
private fun Top(vm:MynessState,wide:Boolean) {
    Row(Modifier.fillMaxWidth().height(if(wide) 74.dp else 62.dp).padding(horizontal=if(wide) 25.dp else 13.dp),
        verticalAlignment=Alignment.CenterVertically) {
        Brand(!wide)
        Spacer(Modifier.weight(1f))
        val online=vm.peers.count{vm.connected(it.id)}
        if(wide || vm.peers.isNotEmpty()) {
            Dot(if(online>0 || vm.endpoints.isNotEmpty()) Mint else Hint)
            Spacer(Modifier.width(7.dp))
            Label(if(vm.peers.isEmpty()) "Локальная сеть" else "$online / ${vm.peers.size}"+if(wide)" в сети" else "",
                13,Soft)
            Spacer(Modifier.width(if(wide) 16.dp else 3.dp))
        }
        if(vm.searching) Box(Modifier.size(44.dp), contentAlignment=Alignment.Center) {
            CircularProgressIndicator(Modifier.size(17.dp),Lilac,strokeWidth=2.dp)
        } else GlyphButton("refresh","Обновить список",action=vm::refresh)
        GlyphButton("settings","Настройки"){vm.settings=true}
    }
    HorizontalDivider(color=Rule)
}
@Composable
private fun MacsRail(vm:MynessState) {
    Column(Modifier.width(225.dp).fillMaxHeight().background(Sidebar).padding(horizontal=14.dp)) {
        Spacer(Modifier.height(15.dp))
        Row(Modifier.padding(start=9.dp),verticalAlignment=Alignment.CenterVertically) {
            Label("Маки",15,Ink,FontWeight.SemiBold,Modifier.weight(1f))
            GlyphButton("plus","Добавить Mac",box=40){vm.add=true}
        }
        Spacer(Modifier.height(7.dp))
        LazyColumn(Modifier.weight(1f),verticalArrangement=Arrangement.spacedBy(8.dp)) {
            items(vm.peers,key={it.id}) { p ->
                val selected = p.id==vm.selected
                val online=vm.connected(p.id)
                Row(Modifier.fillMaxWidth().plate(if(selected) Color(0xff1f1d2b) else Color.Transparent,14,
                    if(selected) Lilac.copy(.24f) else Color.Transparent)
                    .combinedClickable(onClick={vm.select(p.id)},onLongClick={vm.rename=p})
                    .padding(horizontal=10.dp,vertical=17.dp),verticalAlignment=Alignment.CenterVertically) {
                    DeviceArt(p.model,50)
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f),verticalArrangement=Arrangement.spacedBy(5.dp)) {
                        Label(p.label,14,Ink,FontWeight.SemiBold)
                        Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(6.dp)) {
                            Dot(if(online) Mint else Hint,6)
                            Label(if(online)"В сети" else if(p.id in vm.endpoints)"Найден" else "Не в сети",12,Soft)
                        }
                    }
                }
            }
            item { Row(Modifier.fillMaxWidth().clip(shape()).clickable{vm.add=true}.padding(14.dp),
                verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(9.dp)) {
                Symbol("plus",Soft,17)
                Label("Добавить Mac",13,Soft)
            } }
        }
        Row(Modifier.fillMaxWidth().clip(shape()).clickable {vm.settings=true}.padding(12.dp),
            verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(9.dp)) {
            Symbol("sliders",Soft,18); Label("Маки и доступ",14,Soft)
        }
        Spacer(Modifier.height(13.dp))
    }
}
@Composable
private fun MacStrip(vm:MynessState) {
    LazyRow(Modifier.fillMaxWidth().padding(horizontal=15.dp,vertical=11.dp).plate(Tile,15).padding(4.dp),
        verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(4.dp)) {
        items(vm.peers,key={it.id}) { p ->
            val selected = vm.selected==p.id
            Row(Modifier.plate(if(selected) Raised else Color.Transparent,11,if(selected) Rule else Color.Transparent)
                .combinedClickable(onClick={vm.select(p.id)},onLongClick={vm.rename=p})
                .height(40.dp).padding(horizontal=13.dp),verticalAlignment=Alignment.CenterVertically,
                horizontalArrangement=Arrangement.spacedBy(7.dp)) {
                Symbol(when(p.model){"book"->"laptop";"mini","studio"->"mini";else->"monitor"},if(selected)Lilac else Soft,17)
                Label(p.label,13,if(selected)Ink else Soft,mod=Modifier.widthIn(max=138.dp))
                Dot(if(vm.connected(p.id)) Mint else Hint,6)
            }
        }
        item {GlyphButton("plus","Добавить Mac",box=40){vm.add=true}}
    }
}

@Composable
private fun Start(vm:MynessState) {
    Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color(0xff11101a),Base,Base))),
        contentAlignment=Alignment.Center) {
        Column(Modifier.widthIn(max=548.dp).fillMaxWidth().verticalScroll(rememberScrollState()).padding(24.dp),
            horizontalAlignment=Alignment.CenterHorizontally) {
            DeviceArt("book",118)
            Spacer(Modifier.height(18.dp))
            if (vm.enrolling) {
                Label("Твои Маки",26,Ink,FontWeight.Bold)
                Spacer(Modifier.height(18.dp))
                Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(12.dp)) {
                    CircularProgressIndicator(Modifier.size(20.dp),color=Lilac,strokeWidth=2.dp)
                    Label(vm.enrollmentMessage,15,Soft,lines=3)
                }
                Spacer(Modifier.height(20.dp))
                TextButton(onClick=vm::skipInvitation){ Text("Другой Mac",color=Soft) }
                return@Column
            }
            Label("Подключи свой Mac",26,Ink,FontWeight.Bold)
            Spacer(Modifier.height(9.dp))
            Text("Открой Myness Bridge на Маке и подключи оба устройства к одной сети Wi-Fi.",
                color=Soft,fontSize=15.sp,lineHeight=22.sp,textAlign=TextAlign.Center,modifier=Modifier.widthIn(max=384.dp))
            Spacer(Modifier.height(29.dp))
            Nearby(vm)
            Spacer(Modifier.height(19.dp))
            Row(verticalAlignment=Alignment.CenterVertically) {
                TextButton(onClick={vm.add=true}) { Text("Как подключиться",color=Lilac) }
                TextButton(onClick={vm.importAddress=true}) { Text("По адресу",color=Lilac) }
            }
        }
    }
}
@Composable
fun Nearby(vm:MynessState) {
    val found=vm.available
    Column(Modifier.fillMaxWidth().plate(Sidebar,19)) {
        if(found.isEmpty()) Row(Modifier.padding(21.dp),verticalAlignment=Alignment.CenterVertically) {
            if(vm.networkError==null) CircularProgressIndicator(Modifier.size(20.dp),Lilac,strokeWidth=2.dp)
            else Symbol("warning",Danger)
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f)) {
                Label(vm.networkError ?: "Поиск Маков в сети…",15,Ink,FontWeight.SemiBold,lines=3)
                if(vm.networkError==null) Label("Доступные устройства появятся здесь",13,Soft,lines=2)
            }
            GlyphButton("refresh","Повторить поиск",action=vm::refresh)
        }
        found.forEachIndexed { index,e ->
            if(index>0) HorizontalDivider(color=Rule)
            Row(Modifier.fillMaxWidth().clickable { vm.pair(e) }.padding(horizontal=16.dp,vertical=18.dp),
                verticalAlignment=Alignment.CenterVertically) {
                DeviceArt(e.model,57)
                Spacer(Modifier.width(13.dp))
                Column(Modifier.weight(1f)) {
                    Label(e.label,15,Ink,FontWeight.SemiBold)
                    Label("Подключить",13,Lilac)
                }
                Symbol("forward",Lilac)
            }
        }
    }
}
