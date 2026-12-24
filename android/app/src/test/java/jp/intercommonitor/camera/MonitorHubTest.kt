package jp.intercommonitor.camera

import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.DataOutputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class MonitorHubTest {
    @Test
    fun sendsFramesToMultipleMonitorsAndKeepsOtherConnections() {
        val localhost = InetAddress.getLoopbackAddress()
        ServerSocket(0, 2, localhost).use { first ->
            ServerSocket(0, 2, localhost).use { second ->
                first.soTimeout = 5000
                second.soTimeout = 5000
                val connected = CountDownLatch(1)
                val command = CountDownLatch(1)
                val hub = MonitorHub(
                    50000, 50001,
                    listOf(InetSocketAddress(localhost, first.localPort), InetSocketAddress(localhost, second.localPort)),
                    "CAPS SIZES=640x480 MAX_ZOOM=2\n",
                    onCommand = { if (it == "FPS 3") command.countDown() },
                    onStatus = { if (it.contains("2台")) connected.countDown() },
                    onError = { _, _ -> }
                )
                hub.start()
                try {
                    first.accept().use { a ->
                        second.accept().use { b ->
                            a.soTimeout = 5000
                            b.soTimeout = 5000
                            assertEquals("CAPS SIZES=640x480 MAX_ZOOM=2", readMonitorCommand(a.getInputStream().bufferedReader()))
                            assertEquals("CAPS SIZES=640x480 MAX_ZOOM=2", readMonitorCommand(b.getInputStream().bufferedReader()))
                            assertTrue(connected.await(5, TimeUnit.SECONDS))
                            val packet = ByteArrayOutputStream().also {
                                writeFrame(DataOutputStream(it), Status(80, 1, 25, 4, 1009, false), byteArrayOf(1, 2, 3))
                            }.toByteArray()
                            hub.broadcast(packet)
                            assertArrayEquals(packet, a.getInputStream().readNBytes(packet.size))
                            assertArrayEquals(packet, b.getInputStream().readNBytes(packet.size))
                            a.getOutputStream().write("FPS 3\n".toByteArray())
                            a.getOutputStream().flush()
                            assertTrue(command.await(5, TimeUnit.SECONDS))
                            a.close()
                            hub.broadcast(packet)
                            assertArrayEquals(packet, b.getInputStream().readNBytes(packet.size))
                        }
                    }
                } finally {
                    hub.stop()
                }
            }
        }
    }

    @Test
    fun validatesPortsAndMultipleAddresses() {
        assertEquals(50000, parsePort("50000"))
        assertNull(parsePort("0"))
        assertNull(parsePort("65536"))
        assertEquals(2, parseMonitorAddresses("192.168.1.10, 192.168.1.11")?.size)
        assertEquals(1, parseMonitorAddresses("192.168.1.10,192.168.1.10")?.size)
        assertEquals(emptyList<Any>(), parseMonitorAddresses(""))
        assertNull(parseMonitorAddresses("192.168.1.10,invalid"))
    }
}
