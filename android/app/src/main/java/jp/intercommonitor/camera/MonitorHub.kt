package jp.intercommonitor.camera

import java.io.BufferedReader
import java.io.DataOutputStream
import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

internal class MonitorHub(
    private val discoveryPort: Int,
    private val streamPort: Int,
    private val manualTargets: List<InetSocketAddress>,
    private val caps: String,
    private val onCommand: (String) -> Unit,
    private val onStatus: (String) -> Unit,
    private val onError: (String, IOException) -> Unit
) {
    private val running = AtomicBoolean(false)
    private val peers = ConcurrentHashMap<InetSocketAddress, Peer>()
    @Volatile private var discovery: DatagramSocket? = null
    @Volatile private var coordinator: Thread? = null
    @Volatile private var lastFailure: String? = null

    fun start() {
        check(running.compareAndSet(false, true))
        coordinator = Thread({ discoverLoop() }, "monitor-discovery").also { it.start() }
    }

    fun stop() {
        running.set(false)
        discovery?.close()
        coordinator?.interrupt()
        peers.values.forEach { it.close() }
    }

    fun broadcast(frame: ByteArray) {
        peers.values.forEach { it.offer(frame) }
    }

    private fun reportStatus() {
        if (!running.get()) return
        val connected = peers.values.filter { it.connected.get() }
            .map { "${it.address.address.hostAddress}:${it.address.port}" }.sorted()
        onStatus(if (connected.isEmpty()) {
            lastFailure ?: if (manualTargets.isEmpty()) "視聴端末を自動探索中（UDP $discoveryPort）" else "視聴端末に接続中"
        } else {
            "映像送信中（${connected.size}台）\n${connected.joinToString("\n")}"
        })
    }

    private fun connect(address: InetSocketAddress) {
        if (!running.get()) return
        val peer = Peer(address)
        if (peers.putIfAbsent(address, peer) == null) {
            Thread({ peer.run() }, "monitor-${address.address.hostAddress}").start()
        }
    }

    private fun failure(message: String, error: IOException) {
        lastFailure = "$message: ${error.message ?: error.javaClass.simpleName}"
        onError(message, error)
        reportStatus()
    }

    private fun discoverLoop() {
        reportStatus()
        while (running.get()) {
            if (manualTargets.isNotEmpty()) {
                manualTargets.forEach { connect(it) }
                try {
                    Thread.sleep(2000)
                } catch (_: InterruptedException) {
                    Thread.currentThread().interrupt()
                    return
                }
                continue
            }
            try {
                DatagramSocket().use { udp ->
                    discovery = udp
                    udp.broadcast = true
                    udp.soTimeout = 400
                    val hello = "INTERCOM_HELLO".toByteArray(Charsets.UTF_8)
                    udp.send(DatagramPacket(hello, hello.size, InetAddress.getByName("255.255.255.255"), discoveryPort))
                    val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(2)
                    while (running.get() && System.nanoTime() < deadline) {
                        val data = ByteArray(128)
                        val response = DatagramPacket(data, data.size)
                        try {
                            udp.receive(response)
                            val ack = String(data, 0, response.length, Charsets.UTF_8)
                            if (ack == "INTERCOM_ACK $streamPort") {
                                connect(InetSocketAddress(response.address, streamPort))
                            }
                        } catch (_: SocketTimeoutException) {
                            // Continue collecting replies from other monitors.
                        }
                    }
                }
            } catch (e: IOException) {
                if (running.get()) {
                    failure("視聴端末の探索に失敗", e)
                    try {
                        Thread.sleep(2000)
                    } catch (_: InterruptedException) {
                        Thread.currentThread().interrupt()
                        return
                    }
                }
            } finally {
                discovery = null
            }
        }
    }

    private inner class Peer(val address: InetSocketAddress) {
        val connected = AtomicBoolean(false)
        private val socket = Socket()
        private val frames = ArrayBlockingQueue<ByteArray>(1)

        fun offer(frame: ByteArray) {
            if (!connected.get()) return
            if (!frames.offer(frame)) {
                frames.poll()
                frames.offer(frame)
            }
        }

        fun close() {
            try {
                socket.close()
            } catch (e: IOException) {
                if (running.get()) failure("視聴端末の切断に失敗: $address", e)
            }
        }

        fun run() {
            try {
                if (!running.get()) return
                socket.tcpNoDelay = true
                socket.connect(address, 5000)
                val output = DataOutputStream(socket.getOutputStream())
                output.write(caps.toByteArray(Charsets.UTF_8))
                output.flush()
                if (!running.get()) return
                connected.set(true)
                lastFailure = null
                reportStatus()
                val writer = Thread({
                    try {
                        while (running.get() && !socket.isClosed) {
                            val frame = frames.poll(500, TimeUnit.MILLISECONDS) ?: continue
                            output.write(frame)
                            output.flush()
                        }
                    } catch (_: InterruptedException) {
                        Thread.currentThread().interrupt()
                    } catch (e: IOException) {
                        if (running.get()) failure("映像送信に失敗: $address", e)
                    } finally {
                        close()
                    }
                }, "monitor-send-${address.address.hostAddress}")
                writer.start()
                try {
                    val input = socket.getInputStream().bufferedReader(Charsets.UTF_8)
                    while (running.get()) {
                        val line = readMonitorCommand(input) ?: break
                        onCommand(line)
                    }
                } finally {
                    close()
                    writer.interrupt()
                    writer.join()
                }
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            } catch (e: IOException) {
                if (running.get()) failure("視聴端末との通信に失敗: $address", e)
            } finally {
                connected.set(false)
                close()
                peers.remove(address, this)
                reportStatus()
            }
        }
    }
}

internal fun readMonitorCommand(input: BufferedReader): String? {
    val line = StringBuilder()
    while (true) {
        val char = input.read()
        if (char == -1) return if (line.isEmpty()) null else throw IOException("コマンドが途中で終了")
        if (char == '\n'.code) return line.toString()
        if (line.length >= 512) throw IOException("コマンドが長すぎます")
        line.append(char.toChar())
    }
}
