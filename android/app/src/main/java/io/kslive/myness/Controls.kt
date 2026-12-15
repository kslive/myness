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

@Composable
fun PaneMenu(s: Stream, close: () -> Unit, quality: () -> Unit, upload: () -> Unit) {
    val context=LocalContext.current
    val t=s.target
    var guide by remember { mutableStateOf(false) }
    if (guide) {
        Panel("Управление",close) {
            @Composable fun hint(title:String,body:String) {
                Column(verticalArrangement=Arrangement.spacedBy(3.dp)) {
                    Label(title,15,Ink,FontWeight.SemiBold)
                    Label(body,14,Soft,lines=5)
                }
            }
            if (t.window?.device==true) {
                hint("Внутри устройства","Касайся, удерживай и смахивай одним пальцем по экрану.")
                if (t.window.app==SIM && s.simulatorGestures)
                    hint("Жесты iOS","Два пальца управляют симулятором. Для увеличения трансляции отключи «Два пальца» в меню.")
                else hint("Масштаб","Разведи два пальца, чтобы увеличить изображение. Двигай их вместе, чтобы сдвинуть его.")
            } else {
                hint("Клик и контекстное меню","Коснись одним пальцем для клика. Для правого клика коснись двумя или удерживай палец и отпусти.")
                hint("Прокрутка","Проведи одним пальцем вверх, вниз или в сторону.")
                hint("Перетаскивание и выделение","Удерживай палец треть секунды и веди его. Можно также дважды коснуться и потянуть.")
                hint("Масштаб","Разведи два пальца. Сдвигай увеличенную картинку двумя пальцами. Коснись процентов для сброса.")
                if (t.window==null) hint("Рабочие столы","Проведи тремя пальцами в сторону, чтобы переключить рабочий стол. Смахни вверх для Mission Control.")
            }
            HorizontalDivider(color=Rule)
            hint("Тачпад и мышь","Наведи курсор на видео. Поддерживаются клик, правая кнопка и прокрутка. Щипок меняет масштаб трансляции.")
            TextButton(onClick={guide=false}) {Text("Назад к действиям",color=Lilac)}
        }
        return
    }
    Panel(t.name,close) {
        MenuRow("sliders","Качество и задержка",s.info?.let {
            "${it.size.width} × ${it.size.height} · " + if (it.size.hevc)"HEVC" else "H.264"
        },action=quality)
        MenuRow(if(s.audio)"mute" else "sound",if(s.audio)"Выключить звук" else "Включить звук",
            "Системный звук с Мака") { close(); s.toggleAudio() }
        if (s.control && s.ready) {
            HorizontalDivider(color=Rule)
            MenuRow("touch","Как управлять","Жесты на экране, тачпад и мышь") { guide=true }
            if (t.window?.app == SIM) {
                MenuRow("home","Домой в iOS Simulator") {close(); s.press(4,SHIFT or CMD)}
                MenuRow("touch","Два пальца", if(s.simulatorGestures)"Управляют симулятором" else
                    "Масштабируют картинку на Android") {
                    s.simulatorGestures=!s.simulatorGestures
                }
            }
            MenuRow("focus","Вывести на передний план") {close(); s.event(8)}
            if (t.window != null && !t.window.device)
                MenuRow("windows","Подогнать окно на Маке","Изменить пропорции под экран просмотра") {
                    close()
                    s.viewport?.let { v ->
                        val w=(v.width/v.resources.displayMetrics.density).roundToInt().coerceIn(320,3000)
                        val h=(v.height/v.resources.displayMetrics.density).roundToInt().coerceIn(240,2400)
                        s.send(command("resize","w" to w,"h" to h))
                    }
                }
            MenuRow("copy","Скопировать с Мака","Выделенный текст, файл или изображение") {
                close(); s.requestCopy()
            }
            MenuRow("paste","Вставить текст на Мак","Из буфера обмена Android") {
                val text=runCatching {context.getSystemService(ClipboardManager::class.java)
                    .primaryClip?.takeIf{it.itemCount>0}?.getItemAt(0)?.text?.toString()}.getOrNull()
                close()
                if (text.isNullOrEmpty()) s.message("В буфере нет текста") else s.paste(text)
            }
        }
        if (!s.transfer.busy) MenuRow("upload","Отправить файл на Мак","В папку Myness Files",action=upload)
        HorizontalDivider(color=Rule)
        MenuRow("refresh","Переподключиться") {close(); s.reconnect()}
        if (t.window!=null && s.control && mayQuit(t.window.app)) {
            s.vm.libraries[t.peerId]?.apps?.firstOrNull { it.id==t.window.app }?.let { app ->
                MenuRow("power","Завершить приложение",app.name,tint=Danger) {
                    close(); s.vm.quitting=Quitting(t.peerId,app,t.window)
                }
            }
        }
        if (t.window!=null && s.control) MenuRow("power","Закрыть окно на Маке",tint=Danger) {
            close(); s.vm.closing=Closing(t.peerId,t.window)
        }
    }
}

@Composable
fun QualityPanel(s: Stream, close: () -> Unit) {
    Panel("Качество видео",close) {
        Selection(listOf("Авто","Легко","Баланс","Чётко"),s.quality,Modifier.fillMaxWidth(),s::quality)
        val message=listOf("Подстраивается под задержку и нагрузку","Меньше трафика, до 45 кадров/с",
            "До 2048 пикселей и 60 кадров/с","До 3840 пикселей и 60 кадров/с")[s.quality]
        Label(message,14,Soft,lines=3)
        HorizontalDivider(color=Rule)
        @Composable fun Value(label: String,value: String) {
            Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.SpaceBetween){
                Label(label,14,Soft);Label(value,14)
            }
        }
        s.info?.let { info ->
            Value("Видео","${info.size.width} × ${info.size.height} · "+if(info.size.hevc)"HEVC" else "H.264")
            Value("Получено от Mac","${s.sourceFps} к/с")
            Value("Передано на экран","${s.fps} к/с")
            Value("Обработка на Android",if (s.displayDelay<0) "—" else "${s.displayDelay} мс")
            s.hardwareDecoder?.let { hw ->
                Value("Декодер",if(hw)"Аппаратный" else "Программный")
            }
            Value("Отклик Mac (RTT)",if(s.ping<0)"—" else "${s.ping} мс")
            Value("Скорость","%.1f Мбит/с".format(s.rate))
            if(s.ready && s.sourceFps<10 && s.ping>=0 && s.ping<70)
                Label("Если на Mac ничего не меняется, новые кадры могут не приходить.",13,Soft,lines=3)
        }
        if (!s.control && s.ready) Label("Чтобы управлять окном, разреши Myness Bridge Универсальный доступ на Маке.",14,Soft,lines=4)
    }
}

@Composable
fun KeyboardBar(s: Stream, close: () -> Unit) {
    var entry by remember { mutableStateOf("") }
    val focus=remember { FocusRequester() }
    fun commit() {
        if (entry.isNotEmpty()) {s.type(entry);entry=""} else s.press(36)
    }
    Column(Modifier.fillMaxWidth().padding(horizontal=10.dp,vertical=5.dp)) {
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(bottom=6.dp),horizontalArrangement=Arrangement.spacedBy(5.dp)) {
            @Composable fun Key(label: String, code: Int, flags: Int=0) {
                Box(Modifier.plate(Tile,9).clickable{s.press(code,flags)}
                    .height(36.dp).widthIn(min=40.dp).padding(horizontal=10.dp),contentAlignment=Alignment.Center) {
                    Label(label,14)
                }
            }
            Key("Esc",53);Key("Tab",48);Key("⌘A",0,CMD);Key("⌘C",8,CMD);Key("⌘V",9,CMD)
            Key("⌘Z",6,CMD);Key("←",123);Key("↑",126);Key("↓",125);Key("→",124)
            Key("⌫",51);Key("↵",36)
        }
        Row(Modifier.fillMaxWidth(),verticalAlignment=Alignment.CenterVertically) {
            BasicTextField(entry,{entry=it.take(8192)},Modifier.weight(1f).focusRequester(focus).plate(Tile,11)
                .padding(12.dp),singleLine=true,textStyle=TextStyle(color=Ink,fontSize=15.sp),
                cursorBrush=SolidColor(Lilac),keyboardOptions=KeyboardOptions(imeAction=ImeAction.Send),
                keyboardActions=KeyboardActions(onSend={commit()}),decorationBox={inner->
                    if(entry.isEmpty())Label("Ввести текст",14,Hint)
                    inner()
                })
            GlyphButton("enter",if(entry.isEmpty())"Enter" else "Отправить текст",Lilac){commit()}
            GlyphButton("close","Скрыть клавиатуру",action=close)
        }
    }
    LaunchedEffect(Unit) { focus.requestFocus() }
}
