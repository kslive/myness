package io.kslive.myness

import org.junit.Assert.*
import org.junit.Test
import java.net.Inet4Address
import java.net.InetAddress
import java.io.ByteArrayOutputStream
import java.io.DataOutputStream

class BonjourTest {
    private val src=InetAddress.getByName("192.168.3.8") as Inet4Address
    private val id="0123456789abcdef0123"
    private val service = "$id-book"
    private fun answer():ByteArray {
        val buf=ByteArrayOutputStream()
        val out=DataOutputStream(buf)
        out.write(Bonjour.request(13).apply { this[2]=0x84.toByte(); this[7]=1; this[11]=2 })
        fun record(pointer:Int, kind:Int, len:Int) {
            out.writeShort(0xc000 or pointer);out.writeShort(kind);out.writeShort(1)
            out.writeInt(10);out.writeShort(len)
        }
        record(12,12,service.length+3)
        val instance=out.size()
        out.writeByte(service.length);out.writeBytes(service);out.writeShort(0xc00c)
        record(instance,33,13)
        out.writeInt(0);out.writeShort(43123)
        val host=out.size()
        out.writeByte(4);out.writeBytes("demo");out.writeShort(0xc019)
        record(host,1,4)
        out.write(src.address)
        return buf.toByteArray()
    }
    @Test fun resolvesOnlyVerifiedLocalResponse() {
        val bytes=answer()
        assertEquals(listOf(Endpoint(id,"book","192.168.3.8",43123)), Bonjour.endpoints(bytes,13,src))
        assertTrue(Bonjour.endpoints(bytes,4,src).isEmpty())
        val fake=InetAddress.getByName("192.168.3.15") as Inet4Address
        assertTrue(Bonjour.endpoints(bytes,13,fake).isEmpty())
        for (i in bytes.indices) assertTrue(Bonjour.endpoints(bytes.copyOf(i),13,src).isEmpty())
        // Compression loop and malformed length
        bytes[12]=0xc0.toByte(); bytes[13]=12
        assertTrue(Bonjour.endpoints(bytes,13,src).isEmpty())
    }
    @Test fun acceptsPrivateBridgeHintsOnly() {
        val addr="$service@192.168.3.8:43123"
        assertEquals(addr,parseBridgeCode("myness://$addr")!!.single().bridgeCode())
        assertEquals(2,parseBridgeCode("$addr\n00000000000000000001-mac@10.1.1.2:50120")!!.size)
        for (invalid in listOf("127.0.0.1:8080","8.8.8.8:9090","10.3.0.1:80","host:8080",
            "10.0.0.255:65536","10.0.2.257:9000","192.168.1.11:9090/")) {
            assertNull(parseBridgeCode("$service@$invalid"))
        }
        assertNull(parseBridgeCode("other@192.168.3.8:4300"))
    }
}
