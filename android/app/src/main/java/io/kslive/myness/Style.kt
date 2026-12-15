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
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.drawscope.*
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.semantics.*

val Base = Color(0xff0a0a0e)
val Sidebar = Color(0xff0d0e13)
val Tile = Color(0xff19191f)
val Raised = Color(0xff24242b)
val Rule = Color.White.copy(alpha=.085f)
val Ink = Color(0xfff3f3f6)
val Soft = Color(0xffa4a4b0)
val Hint = Color(0xff848590)
val Lilac = Color(0xffb7a3ff)
val Sky = Color(0xff87c5ff)
val Mint = Color(0xff55dcb0)
val Danger = Color(0xffff8383)
val AppScheme = darkColorScheme(primary=Lilac,onPrimary=Base,background=Base,onBackground=Ink,
    surface=Tile,onSurface=Ink,onSurfaceVariant=Soft,outline=Rule,error=Danger,
    secondary=Sky,surfaceContainer=Tile,surfaceContainerHigh=Raised)
fun shape(radius: Int = 14) = RoundedCornerShape(radius.dp)
fun Modifier.plate(fill:Color=Tile, radius:Int=14, line:Color=Rule) =
    clip(shape(radius)).background(fill).border(1.dp,line,shape(radius))

@Composable
fun Symbol(name:String, tint:Color=Soft, size:Int=20, description:String?=null, solid:Boolean=false) {
    val path=remember(name){PathParser().parsePathString(checkNotNull(paths[name]) { name }).toPath()}
    Canvas(Modifier.size(size.dp).semantics{if(description!=null) contentDescription=description}) {
        scale(this.size.width/24f, pivot=Offset.Zero) {
            drawPath(path,tint,style=if(solid) Fill else Stroke(if(name=="more") 3f else 1.65f,
                cap=StrokeCap.Round,join=StrokeJoin.Round))
        }
    }
}
@Composable
fun GlyphButton(name:String,label:String,tint:Color=Soft,box:Int=44,active:Boolean=false,action:()->Unit) {
    Box(Modifier.size(box.dp).clip(shape(11)).background(if(active) Lilac.copy(.14f) else Color.Transparent)
        .clickable(onClickLabel=label,onClick=action),contentAlignment=Alignment.Center) {
        Symbol(name,if(active) Lilac else tint,if(box<38) 17 else 21,description=label)
    }
}
@Composable
fun Dot(color: Color=Mint, size:Int=7) = Box(Modifier.size(size.dp).background(color,CircleShape))
@Composable
fun Label(value:String, size:Int=14, color:Color=Ink, weight:FontWeight=FontWeight.Medium,
          mod:Modifier=Modifier, lines:Int=1) {
    Text(value,mod,color=color,fontSize=size.sp,lineHeight=(size*1.35f).sp,fontWeight=weight,
        maxLines=lines,overflow=TextOverflow.Ellipsis)
}
@Composable
fun Action(label:String,primary:Boolean=true,enabled:Boolean=true,icon:String?=null,click:()->Unit) {
    val c = if(primary) Base else Ink
    Button(onClick=click,enabled=enabled,shape=shape(12),colors=ButtonDefaults.buttonColors(
        containerColor=if(primary) Lilac else Raised,contentColor=c),
        contentPadding=PaddingValues(horizontal=18.dp,vertical=11.dp)) {
        if(icon!=null) {Symbol(icon,c,18); Spacer(Modifier.width(8.dp))}
        Label(label,14,if(enabled)c else Hint,FontWeight.SemiBold)
    }
}
@Composable
fun Brand(compact:Boolean = false) {
    val ribbons=remember { listOf(
        "M0 80C10 67 15.3 26.1 27 19.6C30 18.1 38 25 40 31C29 32 32 81.5 0 80Z",
        "M33 18C46 18 47 57 58 63C55 69 52 73 46 73C32 73 35 32 27 19.6C28.8 18.6 30.8 18 33 18Z",
        "M46 73C56 64 57 26 68 19.6C70 18.6 78 24 81 30C71 39 66 73 46 73Z",
        "M74 18C91 18 84 65 100 80C70 85 77 35 68 19.6C69.8 18.6 71.8 18 74 18Z"
    ).map { PathParser().parsePathString(it).toPath() } }
    Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(9.dp)) {
        Canvas(Modifier.size(if(compact) 28.dp else 35.dp)) {
            scale(size.width/100f,pivot=Offset.Zero) {
                ribbons.forEachIndexed { i,p ->
                    val colors=if(i%2==0) listOf(Color(0xff6353ca),Color(0xffb09aff)) else listOf(Color(0xffe6e1ff),Color(0xff725ed8))
                    drawPath(p,Brush.verticalGradient(colors,16f,80f))
                }
            }
        }
        Text("Myness",fontSize=if(compact) 20.sp else 23.sp,fontWeight=FontWeight.Bold,
             color=Ink,letterSpacing=(-.8).sp)
    }
}

@Composable
fun DeviceArt(kind:String, width:Int=78) {
    val mobile=kind=="devices"
    Canvas(Modifier.size(width.dp,(width*.65f).dp)){
        val factor = size.width/96f
        scale(factor,pivot=Offset.Zero) {
            val metal=Brush.linearGradient(listOf(Color(0xffdadde7),Color(0xff5b6173),
                Color(0xffabb0b9),Color(0xff505260)),Offset.Zero,Offset(83f,48f))
            val palette=if(mobile) listOf(Color(0xff09224d),Color(0xff0e579e),Color(0xff69c7fd))
                else listOf(Color(0xff221750),Color(0xff47339c),Color(0xffba9dfd))
            fun panel(w:Float,h:Float,r:Float) {
                drawRoundRect(metal, size=Size(w,h),cornerRadius=CornerRadius(r))
                drawRoundRect(Color(0xff0e101c),Offset(1f,1f),Size(w-2,h-2),CornerRadius(r-1f))
                val content=Path().apply {addRoundRect(RoundRect(Rect(2.6f,2.6f,w-2.6f,h-2.6f), CornerRadius(r-2f)))}
                clipPath(content) {
                    drawRect(Brush.linearGradient(palette,Offset.Zero,Offset(w*.25f,h)), size=Size(w,h))
                    repeat(19) { n ->
                        val q=n/18f
                        val path=Path().apply {
                            moveTo(-3f,h*(.41f+q*.5f))
                            cubicTo(w*.37f,h*(1.4f-q*.42f),w*.61f,h*(.14f+q*.7f),w+2f,h*(.5f-q*.3f))
                        }
                        drawPath(path,Color.White.copy(.07f+q*.27f),style=Stroke(.48f))
                    }
                }
            }
            when(kind) {
                "devices" -> {
                    rotate(-9f,pivot=Offset(40f,30f)) { translate(4f,11f) { panel(67f,44f,6f) } }
                    rotate(7f,pivot=Offset(66f,28f)) { translate(49f,2f) {
                        panel(31f,58f,7f)
                        drawRoundRect(Base,Offset(10f,4f),Size(11f,3.8f),CornerRadius(3f))
                    } }
                }
                "book" -> {
                    translate(10f,4f){ panel(76f,50f,5f) }
                    drawRoundRect(metal,Offset(2f,52f),Size(92f,5f),CornerRadius(2f))
                    drawRoundRect(Hint,Offset(40f,52f),Size(16f,2.3f),CornerRadius(2f))
                }
                "mini","studio" -> {
                    val top=if(kind=="mini")16f else 6f
                    drawRoundRect(metal,Offset(6f,top),Size(84f,54f-top),CornerRadius(9f))
                    drawRoundRect(Color(0xffc7c9d4),Offset(6f,top),Size(84f,38f-top),CornerRadius(8f))
                    drawCircle(Color(0xff444653),5f,Offset(48f,(38f+top)/2))
                    drawRoundRect(Base,Offset(17f,44f),Size(10f,2f),CornerRadius(1f))
                    drawCircle(Ink,1.3f,Offset(78f,45f))
                }
                else -> {
                    drawRect(metal,Offset(40f,45f),Size(16f,14f))
                    drawRoundRect(metal,Offset(33f,58f),Size(30f,3f),CornerRadius(1f))
                    translate(5f,1f) { panel(86f,50f,5f) }
                }
            }
        }
    }
}
@Composable
fun AppArt(vm:MynessState,id:String,app:MacApp,size:Int) {
    val image=vm.icon(id,app)
    if(image!=null) Image(image.asImageBitmap(),null,Modifier.size(size.dp))
    else Box(Modifier.size(size.dp).background(Brush.linearGradient(listOf(Color(0xff48465d),Tile)),shape(size/4)),
        contentAlignment=Alignment.Center) {
        if(app.simulator) Symbol("device",Sky,size/2) else Label(app.name.take(1),size/2,Ink,FontWeight.Bold)
    }
}
@Composable
fun Selection(items: List<String>, index: Int, modifier:Modifier=Modifier, select:(Int)->Unit) {
    Row(modifier.clip(shape(12)).background(Tile).padding(3.dp)) {
        items.forEachIndexed { i,title ->
            Box(Modifier.weight(1f).clip(shape(9)).background(if(index==i) Color(0xff34343e) else Color.Transparent)
                .clickable { select(i) }.padding(horizontal=4.dp,vertical=10.dp),contentAlignment=Alignment.Center) {
                Label(title,13,if(index==i) Ink else Soft,FontWeight.SemiBold)
            }
        }
    }
}
