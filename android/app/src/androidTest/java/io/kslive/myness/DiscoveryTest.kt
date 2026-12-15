package io.kslive.myness

import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class DiscoveryTest {
    @Test fun browseAndResolve() {
        val args = InstrumentationRegistry.getArguments()
        val id = args.getString("fixture").orEmpty()
        assumeTrue(id.length==20 && args.getString("lan")=="true")
        val inst = InstrumentationRegistry.getInstrumentation()
        val result = CountDownLatch(1)
        val discovery = Discovery(inst.targetContext) { services,_ ->
            val peer = services[id]
            if (peer != null && peer.model=="book" && peer.port>0) result.countDown()
        }
        try {
            inst.runOnMainSync { discovery.start() }
            assertTrue(result.await(30,TimeUnit.SECONDS))
        } finally { inst.runOnMainSync { discovery.stop() } }
    }
}
