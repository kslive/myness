package io.kslive.myness

import kotlin.math.*

data class Point(val x: Double, val y: Double) {
    operator fun plus(p: Point) = Point(x+p.x,y+p.y)
    operator fun minus(p: Point) = Point(x-p.x,y-p.y)
    operator fun times(t: Double) = Point(x*t,y*t)
    val length get() = hypot(x,y)
}

data class Viewport(val width: Double, val height: Double, val frame: VideoSize,
                    val zoom: Double = 1.0, private val pan: Point = Point(0.0,0.0)) {
    init { require(width>0 && height>0 && zoom in 1.0..5.0) }
    val fit = min(width/frame.width,height/frame.height)
    val w = frame.width*fit*zoom
    val h = frame.height*fit*zoom
    private fun bound(shift: Double, limit: Double): Double {
        val overflow = max(0.0,limit/2)
        return shift.coerceIn(-overflow,overflow)
    }
    val x = (width-w)*.5 + bound(pan.x,w-width)
    val y = (height-h)*.5 + bound(pan.y,h-height)
    val center get() = Point(width/2,height/2)
    fun normalized(p: Point) = Point((p.x-x)/w,(p.y-y)/h)
    fun contains(p: Point) = p.x in x..(x+w) && p.y in y..(y+h)
    /** Keep the image point at the centre fixed through bitrate and layout changes. */
    fun reframe(newWidth:Double, newHeight:Double, next:VideoSize):Viewport {
        val focus=normalized(center)
        val nextRect=Viewport(newWidth,newHeight,next,zoom)
        return nextRect.copy(pan=Point((.5-focus.x)*nextRect.w,(.5-focus.y)*nextRect.h))
    }
    fun transform(factor: Double, from: Point = center, to: Point = from): Viewport {
        val next = (zoom * factor).coerceIn(1.0,5.0)
        val ratio = next/zoom
        val newCenter = to + (Point(x+w/2,y+h/2) - from)*ratio
        return copy(zoom=next,pan=newCenter-center)
    }
}
