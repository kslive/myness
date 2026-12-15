package io.kslive.myness

// Count distinct buffers submitted to the display after decoding and the black-frame gate.
// This excludes scanout and panel latency.
internal class FrameMeter {
    private var lastStamp=Long.MIN_VALUE
    private var count=0
    private var ageTotal=0L
    private var ageCount=0
    data class Sample(val fps:Int,val delay:Long)
    @Volatile internal var observer:((Long,Long)->Unit)?=null
    @Synchronized fun displayed(stamp:Long,now:Long):Boolean {
        if (stamp>0 && stamp==lastStamp) return false
        lastStamp=stamp
        observer?.invoke(stamp,now)
        count++
        // Packet arrival and the output callback use Android's monotonic clock.
        // Ignore driver timestamps on a different timebase.
        if (stamp>0 && now>=stamp && now-stamp<=2_000_000_000L) {
            ageTotal+=now-stamp
            ageCount++
        }
        return true
    }
    @Synchronized fun sample(dt:Long):Sample {
        val delay=if(ageCount==0) -1L else (ageTotal/ageCount+500_000)/1_000_000
        val rate=((count*1000L+dt/2)/dt.coerceAtLeast(1)).toInt()
        count=0
        ageTotal=0
        ageCount=0
        return Sample(rate,delay)
    }
}
