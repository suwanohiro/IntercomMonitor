package jp.intercommonitor.viewer

import java.io.DataInputStream
import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.atomic.AtomicBoolean

internal class ViewerServer(
    discoveryPort: Int,
    streamPort: Int,
    private val onState: (String) -> Unit,
    private val onFrame: (ViewerFrame) -> Unit
) {
    private val running = AtomicBoolean(false)
    private val udp = DatagramSocket(null)
    private val tcp = ServerSocket()
    private val lock = Any()
    @Volatile private var client: Socket? = null
    val udpPort: Int get() = udp.localPort
    val tcpPort: Int get() = tcp.localPort

    init {
        try {
            udp.bind(InetSocketAddress(discoveryPort))
            tcp.reuseAddress = true
            tcp.bind(InetSocketAddress(streamPort))
        } catch (e: IOException) {
            udp.close()
            tcp.close()
            throw e
        }
    }

    fun start() {
        check(running.compareAndSet(false, true))
        Thread({ discoveryLoop() }, "viewer-discovery").start()
        Thread({ acceptLoop() }, "viewer-receiver").start()
    }

    fun stop() {
        running.set(false)
        udp.close()
        try {
            synchronized(lock) { client?.close() }
        } catch (e: IOException) {
            onState("カメラの切断に失敗: ${e.message}")
        }
        try {
            tcp.close()
        } catch (e: IOException) {
            onState("接続終了に失敗: ${e.message}")
        }
    }

    private fun discoveryLoop() {
        val bytes = ByteArray(128)
        try {
            while (running.get()) {
                val packet = DatagramPacket(bytes, bytes.size)
                udp.receive(packet)
                if (String(bytes, 0, packet.length, Charsets.UTF_8) == "INTERCOM_HELLO") {
                    val reply = "INTERCOM_ACK $tcpPort".toByteArray(Charsets.UTF_8)
                    udp.send(DatagramPacket(reply, reply.size, packet.address, packet.port))
                }
            }
        } catch (e: IOException) {
            if (running.get()) onState("自動検出に失敗: ${e.message}")
        }
    }

    private fun acceptLoop() {
        while (running.get()) {
            try {
                onState("カメラの接続待ち（TCP $tcpPort）")
                tcp.accept().use { socket ->
                    synchronized(lock) {
                        if (!running.get()) return
                        client = socket
                    }
                    socket.tcpNoDelay = true
                    socket.soTimeout = 10000
                    val input = DataInputStream(socket.getInputStream())
                    readCaps(input)
                    socket.soTimeout = 0
                    onState("カメラ接続中: ${socket.inetAddress.hostAddress}")
                    while (running.get()) onFrame(readFrame(input))
                }
            } catch (e: IOException) {
                if (running.get()) onState("接続エラー: ${e.message ?: e.javaClass.simpleName}")
            } finally {
                synchronized(lock) { client = null }
            }
        }
    }
}
