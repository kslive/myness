package io.kslive.myness
import org.junit.Test
import org.junit.Assert.*

class ModelsTest {
    @Test fun discovery() {
        assertEquals("book",parseService("0123456789abcdef0123-book")?.second)
        assertNull(parseService("0123456789abcdef0123-book.local"))
        assertNull(parseService("unknown"))
        val ip=byteArrayOf(10,4,0,20)
        assertTrue(onLink(ip,byteArrayOf(10,4,0,21),24))
        assertTrue(onLink(ip,byteArrayOf(10,4,1,7),23))
        assertFalse(onLink(ip,byteArrayOf(10,4,1,7),24))
        assertFalse(onLink(ip,byteArrayOf(10,4,0,40),27))
        assertFalse(onLink(ip,ip,24))
        assertFalse(onLink(ip,byteArrayOf(10,0,0,1),0))
    }
    @Test fun exactSurface() {
        val first=Window(EMULATOR,1,22,"Android Emulator - Pixel:5554",390,840,false)
        assertTrue(first.selectable)
        assertFalse(first.copy(title="Extended controls").selectable)
        assertFalse(first.copy(app=SIM).selectable)
        assertFalse(first.same(first.copy(pid=2)))
        assertFalse(first.same(first.copy(id=28)))
        assertEquals(22,watch(first,1).getInt("id"))
        assertEquals("desktop",watch(null,1).getString("op"))
        assertFalse(dismiss(first).getBoolean("quit"))
    }
}
