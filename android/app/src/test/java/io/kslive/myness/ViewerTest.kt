package io.kslive.myness

import org.junit.Test
import org.junit.Assert.*

class ViewerTest {
    @Test fun viewCoordinates() {
        for ((w,h) in listOf(1600.0 to 900.0,720.0 to 1300.0,840.0 to 840.0)) {
            for ((fw,fh) in listOf(402 to 874,1440 to 900,412 to 896)) {
                val r = Viewport(w,h,VideoSize(fw,fh,true))
                assertEquals(.5,r.normalized(r.center).x,1e-8)
                assertEquals(.5,r.normalized(r.center).y,1e-8)
                assertFalse(r.contains(Point(-1.0,0.0)))
                if (r.x>1) assertFalse(r.contains(Point(r.x-1,r.height/2)))
                if (r.y>1) assertFalse(r.contains(Point(r.width/2,r.y-1)))
                val z = r.transform(2.5,r.center)
                for (p in listOf(r,z,z.transform(1.0,z.center,z.center+Point(444.0,-54.0)))) {
                    for (n in 0..10) {
                        val point = Point(p.x+p.w*n/10,p.y+p.h*(10-n)/10)
                        assertEquals(n*.1,p.normalized(point).x,1e-8)
                        assertEquals((10-n)*.1,p.normalized(point).y,1e-8)
                    }
                }
                assertEquals(r.x,z.transform(.2).x,1e-8)
                assertEquals(r.y,z.transform(.2).y,1e-8)
            }
        }
    }
    @Test fun nalUnits() {
        val data = byteArrayOf(2,0,1,7,0,1,8,0,0,0,3,11,12,13,0,0,0,1,17)
        val u = AccessUnit.parse(data,true,false)
        assertEquals(7,u.offset)
        assertArrayEquals(byteArrayOf(0,0,0,1,7),u.csd!![0])
        assertArrayEquals(byteArrayOf(0,0,0,1,8),u.csd[1])
        assertArrayEquals(byteArrayOf(0,0,0,1,11,12,13,0,0,0,1,17),data.copyOfRange(7,data.size))
        val h = AccessUnit.parse(byteArrayOf(3,0,1,1,0,1,2,0,1,3,0,0,0,1,1),true,true)
        assertArrayEquals(byteArrayOf(0,0,0,1,1,0,0,0,1,2,0,0,0,1,3),h.csd!!.single())
        for (invalid in listOf(byteArrayOf(),byteArrayOf(-1,-1,-1,-1,1),
            byteArrayOf(0,0,0,2,2),byteArrayOf(0,0,0,0,0))) {
            assertThrows(IllegalArgumentException::class.java){AccessUnit.parse(invalid,false,false)}
        }
        assertThrows(IllegalArgumentException::class.java){AccessUnit.parse(data,true,true)}
    }
    @Test fun blackFlashOrStaticScreen() {
        val gate=BlackFrameGate()
        assertTrue(gate.accept(true,100))
        assertTrue(gate.accept(false,120))
        assertFalse(gate.accept(true,140))
        assertTrue(gate.accept(false,160))
        assertFalse(gate.due(400))
        assertFalse(gate.accept(true,420))
        assertFalse(gate.accept(true,481))
        assertTrue(gate.due(505))
        assertFalse(gate.due(520))
        assertTrue(gate.accept(true,550))
        assertTrue(gate.accept(false,560))
        assertFalse(gate.accept(true,570))
        assertTrue(gate.accept(true,671))
    }
    @Test fun zoomAcrossCodecChanges() {
        val old=Viewport(1280.0,720.0,VideoSize(1920,1080,true)).transform(2.5,Point(330.0,175.0))
        val next=old.reframe(old.width,old.height,VideoSize(1280,720,false))
        assertEquals(old.zoom,next.zoom,0.0)
        assertEquals(old.normalized(old.center).x,next.normalized(next.center).x,1e-8)
        assertEquals(old.normalized(old.center).y,next.normalized(next.center).y,1e-8)
    }
    @Test fun adaptation() {
        val auto = Adaptive(0)
        assertNull(auto.sample(220,0))
        assertEquals(1,auto.sample(160,0))
        assertNull(auto.sample(35,1))
        assertEquals(4,auto.sample(35,1))
        repeat(7){assertNull(auto.sample(20,0))}
        assertEquals(1,auto.sample(20,0))
        auto.select(3)
        repeat(10){assertNull(auto.sample(500,1))}
        assertEquals(3,auto.value)
    }
    @Test fun adaptationTracksSustainedProcessingPressure() {
        val auto = Adaptive(0)
        // Low activity and a one-off stall must not trigger a resize.
        repeat(8) { assertNull(auto.sample(6,0,9,3,200)) }
        assertNull(auto.sample(6,0,60,28,110))
        assertNull(auto.sample(6,0,60,60,14))
        assertNull(auto.sample(6,0,60,37,42))
        assertEquals(1,auto.sample(6,0,60,35,45))
        // Moderate overload alone doesn't drop to 24 fps.
        repeat(10) { assertNull(auto.sample(6,0,45,33,81)) }
        repeat(7) { assertNull(auto.sample(0,0,45,44,12)) }
        assertEquals(2,auto.sample(0,0,45,45,12))
        // Matching rates can still mask a large decoder backlog.
        assertNull(auto.sample(7,0,59,59,93))
        assertEquals(1,auto.sample(7,0,60,60,84))
        assertNull(auto.sample(7,0,45,15,160))
        assertEquals(4,auto.sample(7,0,45,17,141))
        auto.select(2)
        repeat(8) { assertNull(auto.sample(250,6,60,10,300)) }
        assertEquals(2,auto.value)
    }

    @Test fun meterCountsDistinctOutputAndIgnoresUnrelatedClocks() {
        val meter=FrameMeter()
        val now=6_000_000_000L
        assertTrue(meter.displayed(now-8_000_000L,now))
        assertFalse(meter.displayed(now-8_000_000L,now+1))
        assertTrue(meter.displayed(now-4_000_000L,now))
        assertTrue(meter.displayed(now+1,now))
        assertTrue(meter.displayed(0,now))
        assertEquals(FrameMeter.Sample(8,6),meter.sample(500))
        assertEquals(FrameMeter.Sample(0,-1),meter.sample(1000))
        assertTrue(meter.displayed(1,now))
        assertEquals(FrameMeter.Sample(1,-1),meter.sample(1000))
    }

    @Test fun safeFiles() {
        for(n in listOf("../x","file/name","",".env"," hello", "a\\b","x\u202eexe","a".repeat(215))) assertFalse(safeLeaf(n))
        assertTrue(safeLeaf("Документ 1.pdf"))
    }
}
