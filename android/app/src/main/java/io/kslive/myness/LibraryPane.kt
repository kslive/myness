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
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState

@Composable
fun LibraryPane(vm:MynessState,wide:Boolean) {
    val mac=vm.selected
    val current=vm.current
    if(!vm.connected(mac) || current==null) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(26.dp),
            horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.Center) {
            val peer=vm.peers.find { it.id==mac }
            DeviceArt(peer?.model?:"mac",112)
            Spacer(Modifier.height(20.dp))
            Label(vm.name(mac),24,Ink,FontWeight.Bold)
            val error=vm.errors[mac]
            Spacer(Modifier.height(10.dp))
            Text(error ?: if(mac in vm.endpoints) "Подключение…" else "Включи Mac и открой Myness Bridge в той же сети.",
                color=Soft,fontSize=15.sp,textAlign=TextAlign.Center,modifier=Modifier.widthIn(max=450.dp))
            Spacer(Modifier.height(20.dp))
            if(error==null && mac in vm.endpoints) CircularProgressIndicator(Modifier.size(24.dp),color=Lilac)
            else Action("Подключиться снова",icon="refresh"){vm.retry(mac)}
        }
        return
    }
    val query=vm.query.trim()
    val favs=vm.favs
    val recent=vm.recent
    val tab=vm.tab
    val devices=current.devices
    val listMode=vm.listMode
    var actions by remember { mutableStateOf<MacApp?>(null) }
    val groups = remember(current.apps,query,tab,favs,recent) {
        val apps=current.apps.filter{it.name.contains(query,true) || it.id.contains(query,true)}
        val sections=listOf("Работа","Связь","Браузеры","Разработка","Дизайн","Медиа","Утилиты","Другое")
        val grouped = mutableListOf<Pair<String,List<MacApp>>>()
        fun add(title:String,items:List<MacApp>) { if(items.isNotEmpty()) grouped.add(title to items) }
        when(tab) {
            1->add("Открытые",apps.filter { it.active })
            2->add("Избранное",apps.filter { it.id in favs })
            3->add("Недавние",recent.mapNotNull { id->apps.find { it.id==id } })
            else->{
                if(query.isNotEmpty()) add("Результаты",apps)
                else {
                    val rest=apps.filterNot { it.id in favs }
                    add("Избранное",apps.filter { it.id in favs })
                    add("Открытые",rest.filter { it.active })
                    val byCategory=rest.filterNot { it.active }.groupBy { it.category.coerceIn(0,7) }
                    sections.forEachIndexed { index,name -> add(name,byCategory[index].orEmpty()) }
                }
            }
        }
        grouped
    }
    val pad=if(wide) 26.dp else 15.dp
    val state=rememberLazyGridState()
    LaunchedEffect(query,tab,listMode) { state.scrollToItem(0) }
    LazyVerticalGrid(if(listMode) GridCells.Fixed(1) else GridCells.Adaptive(if(wide) 108.dp else 83.dp),
        modifier=Modifier.fillMaxSize(),state=state,
        contentPadding=PaddingValues(start=pad,end=pad,bottom=28.dp,top=if(wide) 26.dp else 3.dp),
        horizontalArrangement=Arrangement.spacedBy(4.dp)) {
        item(span={GridItemSpan(maxLineSpan)}) {
            Column {
                if(wide) {
                    Row(verticalAlignment=Alignment.CenterVertically) {
                        Label(if(vm.choosing) "Окна" else "Приложения",25,Ink,FontWeight.Bold)
                        Spacer(Modifier.width(10.dp))
                        Label(current.apps.size.toString(),13,Soft,mod=Modifier.background(Tile,shape(7)).padding(horizontal=8.dp,vertical=3.dp))
                        Spacer(Modifier.weight(1f))
                        Search(vm,Modifier.width(250.dp))
                    }
                    Spacer(Modifier.height(21.dp))
                }
                if (!current.access.capture || !current.access.control) {
                    Row(Modifier.fillMaxWidth().plate(Color(0xff211d18),14).padding(horizontal=14.dp,vertical=8.dp),
                        verticalAlignment=Alignment.CenterVertically) {
                        Symbol("warning",Color(0xffffcd81))
                        Spacer(Modifier.width(10.dp))
                        Label(if(!current.access.capture) "На Маке нужен доступ к записи экрана" else "Только просмотр. На Маке нужен «Универсальный доступ»",
                            14,Ink,mod=Modifier.weight(1f),lines=3)
                        TextButton(onClick={vm.request(current.access.capture)}) { Text("Настроить") }
                    }
                    Spacer(Modifier.height(12.dp))
                }
                if(query.isEmpty()) {
                    Row(horizontalArrangement=Arrangement.spacedBy(11.dp)) {
                        Feature("Рабочий стол","Весь экран",false,wide,Modifier.weight(1f)) {vm.openWindow(mac,null)}
                        Feature("Симуляторы",if(devices.isEmpty()) "Нет открытых" else "Открыто · ${devices.size}",true,wide,Modifier.weight(1f)) {
                            vm.picker=WindowList(mac,"Симуляторы",devices)
                        }
                    }
                    if(devices.isNotEmpty()) {
                        Spacer(Modifier.height(10.dp))
                        BoxWithConstraints(Modifier.fillMaxWidth()) {
                            val columns = (maxWidth.value/if(wide) 235 else 166).toInt().coerceIn(1,4).coerceAtMost(devices.size)
                            Column(verticalArrangement=Arrangement.spacedBy(8.dp)) {
                                devices.take(columns*2).chunked(columns).forEach { group ->
                                    Row(horizontalArrangement=Arrangement.spacedBy(8.dp)) {
                                        group.forEach { w ->
                                            Device(w,Modifier.weight(1f),{vm.openWindow(mac,w)},{vm.closing=Closing(mac,w)})
                                        }
                                        repeat(columns-group.size){Spacer(Modifier.weight(1f))}
                                    }
                                }
                            }
                        }
                    }
                    Spacer(Modifier.height(if(wide) 13.dp else 18.dp))
                }
                if(!wide) Search(vm,Modifier.fillMaxWidth())
                Row(verticalAlignment=Alignment.CenterVertically) {
                    Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()),
                        horizontalArrangement=Arrangement.spacedBy(3.dp)) {
                        listOf("Все","Открытые","Избранное","Недавние").forEachIndexed { i,title ->
                            val currentTab=vm.tab==i
                            Box(Modifier.clip(shape(9)).background(if(currentTab) Lilac.copy(.13f) else Color.Transparent)
                                .clickable {vm.tab=i}.padding(horizontal=if(wide) 13.dp else 9.dp,vertical=10.dp)) {
                                Label(title,if(wide) 14 else 13,if(currentTab) Lilac else Soft,FontWeight.SemiBold)
                            }
                        }
                    }
                    GlyphButton(if(listMode)"apps" else "list",if(listMode)"Плитки" else "Список"){vm.listMode=!listMode}
                }
            }
        }
        if(groups.isEmpty()) item(span={GridItemSpan(maxLineSpan)}) {
            Column(Modifier.fillMaxWidth().padding(28.dp),horizontalAlignment=Alignment.CenterHorizontally) {
                Symbol(if(tab==2)"star" else "search",Hint,30)
                Spacer(Modifier.height(10.dp))
                Text(if(query.isNotEmpty()) "Ничего не найдено" else when(tab){
                    2->"Удерживай значок приложения, чтобы добавить в избранное"
                    3->"Здесь появятся приложения, которые ты открывал"
                    else ->"Нет приложений"
                },textAlign=TextAlign.Center,color=Soft,fontSize=14.sp)
            }
        }
        groups.forEach { (title,apps) ->
            item(span={GridItemSpan(maxLineSpan)}) {
                Row(Modifier.padding(top=17.dp,bottom=9.dp),verticalAlignment=Alignment.CenterVertically) {
                    Label(title,15,Ink,FontWeight.SemiBold)
                    Spacer(Modifier.width(8.dp)); Label(apps.size.toString(),12,Hint)
                }
            }
            items(apps,key={it.id}) { a ->
                val row=Modifier.fillMaxWidth().clip(shape()).combinedClickable(
                    onClickLabel="Открыть ${a.name}",onClick={vm.openApp(a)},onLongClickLabel="Действия",onLongClick={actions=a})
                if(listMode) Row(row.padding(vertical=8.dp,horizontal=6.dp),verticalAlignment=Alignment.CenterVertically,
                    horizontalArrangement=Arrangement.spacedBy(14.dp)) {
                    AppArt(vm,mac,a,41)
                    Label(a.name,15,Ink,mod=Modifier.weight(1f))
                    if(a.active) Dot()
                    if(vm.opening==a.id) CircularProgressIndicator(Modifier.size(14.dp),strokeWidth=2.dp)
                    GlyphButton("more","Действия для ${a.name}",box=40){actions=a}
                } else Column(row.padding(vertical=8.dp),horizontalAlignment=Alignment.CenterHorizontally) {
                    Box {
                        AppArt(vm,mac,a,if(wide) 63 else 55)
                        if(a.id in favs) Box(Modifier.align(Alignment.BottomEnd).background(Base,CircleShape).padding(2.dp)){
                            Symbol("star",Color(0xffffcd68),14,solid=true)
                        }
                    }
                    Spacer(Modifier.height(4.dp))
                    Text(a.name,Modifier.fillMaxWidth().padding(horizontal=1.dp),color=Ink,textAlign=TextAlign.Center,
                        fontSize=13.sp,lineHeight=16.sp,maxLines=1,overflow=TextOverflow.Ellipsis)
                    Box(Modifier.height(16.dp),contentAlignment=Alignment.Center) {
                        if(vm.opening==a.id) CircularProgressIndicator(Modifier.size(12.dp),strokeWidth=1.5.dp)
                        else if(a.active) Dot(size=5)
                    }
                }
            }
        }
    }
    actions?.let { app ->
        Panel(app.name,{actions=null}) {
            MenuRow("star",if(app.id in favs)"Убрать из избранного" else "В избранное") { vm.toggleFav(app.id); actions=null }
            MenuRow("arrow","Открыть") {vm.openApp(app);actions=null}
            if(app.active && mayQuit(app.id) && current.access.control) {
                MenuRow("power","Завершить приложение",tint=Danger){
                    actions=null
                    vm.quitting=Quitting(mac,app)
                }
            }
            current.windowsOf(app.id).forEach { row ->
                WindowItem(row,{actions=null;vm.openWindow(mac,row)},{actions=null;vm.closing=Closing(mac,row)})
            }
        }
    }
}
@Composable
private fun Search(vm:MynessState,mod:Modifier) {
    val focus=LocalFocusManager.current
    Row(mod.height(46.dp).plate(Tile,13).padding(start=13.dp),verticalAlignment=Alignment.CenterVertically) {
        Symbol("search",Hint,18)
        Spacer(Modifier.width(8.dp))
        BasicTextField(vm.query,{vm.query=it.take(140)},Modifier.weight(1f).semantics{contentDescription="Поиск приложений"},
            textStyle=TextStyle(color=Ink,fontSize=15.sp),cursorBrush=SolidColor(Lilac),singleLine=true,
            decorationBox={inner -> if(vm.query.isEmpty()) Label("Поиск приложений",14,Hint);inner()})
        if(vm.query.isNotEmpty()) GlyphButton("close","Очистить"){vm.query="";focus.clearFocus()}
    }
}
@Composable
private fun Device(w:Window,mod:Modifier,open:()->Unit,close:()->Unit) {
    val color=if(w.app==EMULATOR) Mint else Sky
    Row(mod.plate(Color(0xff15151b),13).combinedClickable(onClick=open,onLongClick=close)
        .padding(horizontal=11.dp,vertical=11.dp),verticalAlignment=Alignment.CenterVertically) {
        Box(Modifier.size(32.dp,37.dp).plate(color.copy(.08f),10,color.copy(.12f)),contentAlignment=Alignment.Center){
            Symbol("device",color,20)
        }
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            Label(w.displayTitle,13,Ink,FontWeight.SemiBold)
            Spacer(Modifier.height(3.dp))
            Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(5.dp)) {
                Dot(if(w.visible)Mint else Hint,5)
                Label(w.dimensions,12,Soft)
            }
        }
    }
}
@Composable
private fun Feature(title:String,sub:String,devices:Boolean,wide:Boolean,mod:Modifier,action:()->Unit) {
    val c=if(devices)Sky else Lilac
    val gradient=Brush.linearGradient(listOf(if(devices)Color(0xff172335)else Color(0xff29203e),Color(0xff14151e)))
    Box(mod.clip(shape(18)).background(gradient).border(1.dp,c.copy(.18f),shape(18))
        .clickable(onClick=action).padding(if(wide) 20.dp else 14.dp)) {
        SymbolBox(c,Modifier.align(Alignment.TopEnd))
        if(wide) Row(Modifier.height(82.dp).padding(end=21.dp),verticalAlignment=Alignment.CenterVertically,
            horizontalArrangement=Arrangement.spacedBy(18.dp)) {
            DeviceArt(if(devices)"devices" else "monitor",94)
            Column(Modifier.weight(1f)) { Label(title,17,Ink,FontWeight.SemiBold,lines=2);Spacer(Modifier.height(3.dp));Label(sub,13,Soft) }
        } else Column {
            DeviceArt(if(devices)"devices" else "monitor",68)
            Spacer(Modifier.height(7.dp))
            Label(title,15,Ink,FontWeight.SemiBold)
            Label(sub,13,Soft)
        }
    }
}
@Composable
private fun SymbolBox(color: Color, modifier:Modifier) {Box(modifier){Symbol("arrow",color,18)}}
