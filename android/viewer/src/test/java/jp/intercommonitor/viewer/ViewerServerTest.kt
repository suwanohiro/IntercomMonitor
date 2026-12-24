package jp.intercommonitor.viewer

import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.Socket
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

class ViewerServerTest {
    @Test
    fun discoversAndReceivesExistingCameraProtocol() {
        val received = CountDownLatch(1)
        val frame = AtomicReference<ViewerFrame>()
        val server = ViewerServer(0, 0, {}, { frame.set(it); received.countDown() })
        server.start()
        try {
            val host = InetAddress.getLoopbackAddress()
            DatagramSocket().use { udp ->
                udp.soTimeout = 5000
                val hello = "INTERCOM_HELLO".toByteArray()
                udp.send(DatagramPacket(hello, hello.size, host, server.udpPort))
                val response = DatagramPacket(ByteArray(128), 128)
                udp.receive(response)
                assertEquals("INTERCOM_ACK ${server.tcpPort}", String(response.data, 0, response.length))
            }
            Socket(host, server.tcpPort).use { socket ->
                val output = DataOutputStream(socket.getOutputStream())
                output.writeBytes("CAPS SIZES=640x480 MAX_ZOOM=2\n")
                output.write(byteArrayOf(80, 1, 25, 4, 3, 0xf1.toByte(), 1, 0, 0, 0, 3, 1, 2, 3))
                output.flush()
                assertTrue(received.await(5, TimeUnit.SECONDS))
                assertEquals(80, frame.get().battery)
                assertEquals(1009, frame.get().version)
                assertTrue(frame.get().update)
                assertArrayEquals(byteArrayOf(1, 2, 3), frame.get().jpeg)
            }
        } finally {
            server.stop()
        }
    }

    @Test
    fun rejectsMalformedFrame() {
        val output = ByteArrayOutputStream()
        DataOutputStream(output).use {
            it.write(byteArrayOf(101, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1))
        }
        try {
            readFrame(DataInputStream(ByteArrayInputStream(output.toByteArray())))
            fail("Invalid battery must be rejected")
        } catch (_: IOException) {
            // Expected.
        }
    }
}
