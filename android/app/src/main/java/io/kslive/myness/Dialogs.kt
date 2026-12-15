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
@Composable
fun Panel(title:String, close:()->Unit, content:@Composable ColumnScope.()->Unit) {
    Dialog(onDismissRequest=close,properties=DialogProperties(usePlatformDefaultWidth=false)) {
        Box(Modifier.fillMaxSize().imePadding().clickable(interactionSource=null,indication=null,onClick=close),
            contentAlignment=Alignment.Center) {
            Column(Modifier.padding(17.dp).widthIn(max=496.dp).fillMaxWidth().heightIn(max=660.dp)
                .plate(Color(0xff141419),23,Rule).clickable(interactionSource=null,indication=null){}
                .padding(start=19.dp,end=19.dp,bottom=19.dp)) {
                Row(Modifier.fillMaxWidth().height(65.dp),verticalAlignment=Alignment.CenterVertically) {
                    Label(title,19,Ink,FontWeight.Bold,Modifier.weight(1f))
                    GlyphButton("close","Закрыть",box=38,action=close)
                }
                HorizontalDivider(color=Rule)
                Column(Modifier.verticalScroll(rememberScrollState()).padding(top=14.dp),
                    verticalArrangement=Arrangement.spacedBy(12.dp),content=content)
            }
        }
    }
}
@Composable
fun MenuRow(icon:String,title:String,detail:String?=null,tint:Color=Lilac,action:()->Unit) {
    Row(Modifier.fillMaxWidth().clip(shape(10)).clickable(onClick=action).heightIn(min=47.dp).padding(horizontal=5.dp,vertical=6.dp),
        verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(12.dp)) {
        Symbol(icon,tint,21)
        Column(Modifier.weight(1f)) {
            Label(title,15,if(tint==Danger)Danger else Ink,FontWeight.Medium,lines=2)
            detail?.let{Label(it,13,Soft,lines=4)}
        }
        Symbol("forward",Hint,16)
    }
}
@Composable
fun WindowItem(row: Window,open:()->Unit,close:()->Unit) {
    Row(Modifier.fillMaxWidth(),verticalAlignment=Alignment.CenterVertically) {
        Row(Modifier.weight(1f).clip(shape(11)).clickable(onClick=open).padding(6.dp),
            verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(12.dp)) {
            Symbol(if(row.device)"device" else "windows",if(row.app==EMULATOR)Mint else Lilac)
            Column(Modifier.weight(1f)) {
                Label(row.displayTitle,15,Ink,FontWeight.Medium,lines=2)
                Label((when(row.app){EMULATOR->"Android · "; SIM->"Simulator · ";else->""})+row.dimensions,13,Soft)
            }
            Symbol("forward",Hint,16)
        }
        GlyphButton("close","Закрыть окно на Маке",action=close)
    }
}
@Composable
private fun Info(text:String) {Text(text,color=Soft,fontSize=14.sp,lineHeight=21.sp)}
@Composable
fun LibraryDialogs(vm:MynessState) {
    if (vm.importAddress) {
        var address by remember { mutableStateOf("") }
        var error by remember { mutableStateOf<String?>(null) }
        Panel("Подключить по адресу",{ vm.importAddress=false }) {
            Info("Вставь адрес Myness Bridge вместе с идентификатором Мака. Для нескольких Маков вставь весь список.")
            OutlinedTextField(address,{address=it.take(3000);error=null},Modifier.fillMaxWidth(),
                minLines=2,maxLines=5,label={Text("Адрес Bridge")},placeholder={Text("ID-модель@IP:порт")},
                textStyle=TextStyle(fontFamily=FontFamily.Monospace,fontSize=14.sp,color=Ink),shape=shape())
            error?.let { Label(it,14,Danger,lines=4) }
            Info("Адрес действует в локальной сети. При первом подключении сверь код на обоих устройствах.")
            Action("Показать Маки",enabled=address.isNotBlank()) {
                error=vm.importMac(address)
                if (error == null) {
                    vm.importAddress=false
                    vm.settings=false
                    vm.add=vm.peers.isNotEmpty() && vm.available.isNotEmpty()
                    if (vm.available.isEmpty()) vm.refresh()
                }
            }
        }
        return
    }
    vm.pairing?.let { prompt ->
        Panel("Сверь код",vm::cancelPair) {
            Info("На ${prompt.endpoint.label} и здесь должен быть один и тот же код. Подтверди его на обоих устройствах.")
            Box(Modifier.fillMaxWidth().plate(Color(0xff221d30),14,Lilac.copy(.2f)).padding(vertical=28.dp),
                contentAlignment=Alignment.Center) {
                Text(prompt.code,fontFamily=FontFamily.Monospace,fontWeight=FontWeight.Bold,color=Lilac,fontSize=22.sp)
            }
            Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.SpaceBetween){
                TextButton(onClick=vm::cancelPair){Text("Отмена",color=Soft)}
                Action("Коды совпадают"){prompt.finish(true)}
            }
        }
        return
    }
    vm.connecting?.let {
        Panel("Подключение",vm::cancelPair) {
            Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(12.dp)) {
                CircularProgressIndicator(Modifier.size(21.dp),color=Lilac,strokeWidth=2.dp)
                Label(it,16)
            }
            Info("Подтверди подключение в Myness Bridge на Маке.")
            TextButton(onClick=vm::cancelPair){Text("Отменить")}
        }
        return
    }
    vm.pairingError?.let { msg ->
        Panel("Не удалось подключиться",{vm.pairingError=null}) {
            Info(msg)
            Info("В меню Bridge выбери «Подключить новый Mac» и снова нажми на этот Mac здесь. Для сопряжения есть три минуты.")
            Action("Понятно"){vm.pairingError=null}
        }
        return
    }
    vm.quitting?.let { q ->
        Panel("Завершить приложение?",{vm.quitting=null}) {
            Label(q.app.name,16,Ink,FontWeight.SemiBold,lines=2)
            Info("На ${vm.name(q.mac)} закроются все окна этого приложения. Мак может попросить сохранить документы.")
            Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.End){
                TextButton(onClick={vm.quitting=null}){Text("Отмена",color=Soft)}
                TextButton(onClick={vm.quitApplication(q)}){Text("Завершить",color=Danger)}
            }
        }
        return
    }
    vm.closing?.let { c->
        Panel("Закрыть окно на Маке?",{vm.closing=null}) {
            Label(c.row.displayTitle,16,Ink,FontWeight.SemiBold,lines=3)
            Info("Окно закроется на ${vm.name(c.mac)}. Чтобы закончить только просмотр, вернись в библиотеку.")
            Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.End){
                TextButton(onClick={vm.closing=null}){Text("Отмена",color=Soft)}
                TextButton(onClick={vm.closeWindow(c)}){Text("Закрыть окно",color=Danger)}
            }
        }
        return
    }
    vm.picker?.let { list ->
        Panel(list.title,{vm.picker=null}) {
            if(list.rows.isEmpty()) Info("Открой Simulator или Android Emulator на ${vm.name(list.mac)}. Запущенные устройства появятся в библиотеке.")
            list.rows.forEachIndexed { index,row ->
                if(index>0)HorizontalDivider(color=Rule)
                WindowItem(row,{vm.openWindow(list.mac,row)},{vm.closing=Closing(list.mac,row)})
            }
        }
        return
    }
    vm.rename?.let { p->
        var label by remember(p.id){mutableStateOf(p.label)}
        var confirm by remember { mutableStateOf(false) }
        Panel(if(confirm) "Забыть Mac?" else "Имя Мака",{vm.rename=null}) {
            if(confirm) {
                Info("Для подключения ${p.label} понадобится заново сверить код. Отозвать доступ планшета на самом Маке можно в меню Bridge.")
                Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.End) {
                    TextButton(onClick={confirm=false}){Text("Отмена",color=Soft)}
                    TextButton(onClick={vm.forget(p.id);vm.rename=null}){Text("Забыть",color=Danger)}
                }
            } else {
                OutlinedTextField(label,{label=it.take(30)},Modifier.fillMaxWidth(),singleLine=true,
                    label={Text("Название на этом устройстве")},shape=shape())
                Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.SpaceBetween) {
                    TextButton(onClick={confirm=true}){Text("Забыть Mac",color=Danger)}
                    Action("Сохранить"){vm.updatePeer(p,label);vm.rename=null}
                }
            }
        }
        return
    }
    if(vm.add) {
        Panel("Добавить Mac",{vm.add=false}) {
            Info("1. Запусти Myness Bridge на нужном Маке. Для доступа к основному MacBook на нём тоже нужен Bridge.")
            Info("2. Подключи оба устройства к одной локальной сети. В меню Bridge выбери «Подключить новый Mac».")
            Info("3. Выбери Mac в списке и сверь код на обоих экранах.")
            Nearby(vm)
            TextButton(onClick={vm.importAddress=true}) { Text("Подключить по адресу",color=Lilac) }
            Info("Если Mac не появился, проверь разрешение на локальную сеть и доступ между устройствами в настройках роутера.")
        }
        return
    }
    if(vm.settings) Panel("Маки и доступ",{vm.settings=false}) {
        vm.peers.forEach { p ->
            MenuRow(if(p.model=="book")"laptop" else "monitor",p.label,if(vm.connected(p.id))"В сети" else "Не в сети") {vm.rename=p}
        }
        MenuRow("plus","Добавить Mac"){vm.add=true}
        HorizontalDivider(color=Rule)
        Label("Качество видео",15,Ink,FontWeight.SemiBold)
        var quality by remember{mutableIntStateOf(vm.vault.quality)}
        Selection(listOf("Авто","Легко","Баланс","Чётко"),quality,Modifier.fillMaxWidth()){
            quality=it;vm.vault.quality=it
        }
        Info("Настройка для новых сеансов. Во время просмотра качество можно поменять отдельно.")
        HorizontalDivider(color=Rule)
        io.kslive.updates.UpdateRow()
    }
}
