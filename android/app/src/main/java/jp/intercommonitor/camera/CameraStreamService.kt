package jp.intercommonitor.camera

import android.Manifest
import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.ImageFormat
import android.graphics.Rect
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.net.wifi.WifiManager
import android.os.BatteryManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import android.util.Range
import android.util.Size
import org.json.JSONException
import java.io.BufferedReader
import java.io.DataOutputStream
import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

class CameraStreamService : Service() {
    private lateinit var worker: HandlerThread
    private lateinit var handler: Handler
    private lateinit var manager: CameraManager
    private lateinit var cameraId: String
    private lateinit var characteristics: CameraCharacteristics
    private lateinit var sizes: List<Size>
    private lateinit var sensor: Rect
    private lateinit var wakeLock: PowerManager.WakeLock
    private lateinit var wifiLock: WifiManager.WifiLock
    private val running = AtomicBoolean(false)
    private val sending = AtomicBoolean(false)
    private val reconnectGeneration = AtomicInteger()
    private val sender = Executors.newSingleThreadExecutor()
    private val updates = Executors.newSingleThreadScheduledExecutor()
    private data class Connection(
        val socket: Socket,
        val output: DataOutputStream,
        val sentFrame: AtomicBoolean = AtomicBoolean(false)
    )
    @Volatile private var socket: Socket? = null
    @Volatile private var discoverySocket: DatagramSocket? = null
    @Volatile private var connection: Connection? = null
    private var cameraFailed = false
    private var device: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var reader: ImageReader? = null
    private var resolution: Size? = null
    private var quality = 60
    private var fps = 2
    private var zoom = 1f
    private var panX = 0.5f
    private var panY = 0.5f
    private var generation = 0
    private val tick = object : Runnable {
        override fun run() {
            if (!running.get() || fps > 5) return
            captureOnce()
            handler.postDelayed(this, 1000L / fps)
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        active = true
        cameraState = "カメラを準備中"
        networkState = "接続を準備中"
        val notifications = getSystemService(NotificationManager::class.java)
        notifications.createNotificationChannel(NotificationChannel("camera", "カメラ稼働中", NotificationManager.IMPORTANCE_LOW))
        val pending = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val notification = Notification.Builder(this, "camera")
            .setSmallIcon(android.R.drawable.ic_menu_camera).setContentTitle("インターホンカメラ稼働中")
            .setContentIntent(pending).setOngoing(true).build()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(1, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA)
        } else {
            startForeground(1, notification)
        }
        worker = HandlerThread("camera").also { it.start() }
        handler = Handler(worker.looper)
        wakeLock = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Intercom:Camera")
        val wifi = applicationContext.getSystemService(WIFI_SERVICE) as WifiManager
        @Suppress("DEPRECATION")
        wifiLock = wifi.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "Intercom:Wifi")
        wakeLock.acquire()
        wifiLock.acquire()
        running.set(true)
        try {
            manager = getSystemService(CameraManager::class.java)
            cameraId = manager.cameraIdList.firstOrNull {
                manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_BACK
            } ?: error("背面カメラがありません")
            characteristics = manager.getCameraCharacteristics(cameraId)
            sizes = characteristics.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
                ?.getOutputSizes(ImageFormat.JPEG)?.toList().orEmpty()
            require(sizes.isNotEmpty()) { "JPEG解像度がありません" }
            sensor = requireNotNull(characteristics.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE))
            resolution = sizes.firstOrNull { it.width == 1280 && it.height == 720 } ?: sizes.first()
            openCamera()
            Thread({ networkLoop() }, "network").start()
            updates.scheduleWithFixedDelay({
                try { UpdateChecker.check(this) }
                catch (e: IOException) { Log.e(TAG, "更新確認に失敗", e) }
                catch (e: JSONException) { Log.e(TAG, "更新情報が不正", e) }
                catch (e: android.content.pm.PackageManager.NameNotFoundException) { Log.e(TAG, "パッケージ情報を取得できません", e) }
            }, 0, 1, TimeUnit.DAYS)
        } catch (e: CameraAccessException) { initializationFailed(e) }
        catch (e: IllegalArgumentException) { initializationFailed(e) }
        catch (e: IllegalStateException) { initializationFailed(e) }
        catch (e: SecurityException) { initializationFailed(e) }
    }

    private fun initializationFailed(error: Exception) {
        cameraFailure("カメラの初期化に失敗", error)
    }

    private fun cameraFailure(message: String, error: Throwable? = null) {
        cameraFailed = true
        cameraState = if (error?.message.isNullOrBlank()) message else "$message: ${error?.message}"
        Log.e(TAG, message, error)
        stopSelf()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_RECONNECT) {
            reconnectGeneration.incrementAndGet()
            networkState = "接続先を変更して再接続中"
            discoverySocket?.close()
            try { socket?.close() } catch (e: IOException) { Log.w(TAG, "再接続の準備に失敗", e) }
        }
        return START_STICKY
    }

    @SuppressLint("MissingPermission")
    private fun openCamera() {
        if (checkSelfPermission(Manifest.permission.CAMERA) != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            throw SecurityException("カメラ権限がありません")
        }
        manager.openCamera(cameraId, object : CameraDevice.StateCallback() {
            override fun onOpened(camera: CameraDevice) {
                if (!running.get()) { camera.close(); return }
                device = camera
                configure()
            }
            override fun onDisconnected(camera: CameraDevice) {
                camera.close()
                device = null
                cameraFailure("カメラが切断されました")
            }
            override fun onError(camera: CameraDevice, error: Int) {
                camera.close()
                device = null
                cameraFailure("カメラエラー: $error")
            }
        }, handler)
    }

    private fun configure() {
        val camera = device ?: return
        val size = resolution ?: return
        generation++
        val current = generation
        handler.removeCallbacks(tick)
        session?.close()
        session = null
        reader?.close()
        val newReader = ImageReader.newInstance(size.width, size.height, ImageFormat.JPEG, 2)
        reader = newReader
        newReader.setOnImageAvailableListener({ source ->
            val image = source.acquireLatestImage() ?: return@setOnImageAvailableListener
            image.use {
                cameraState = "カメラで撮影中"
                val target = connection
                if (target != null && sending.compareAndSet(false, true)) {
                    val buffer = it.planes[0].buffer
                    val bytes = ByteArray(buffer.remaining())
                    buffer.get(bytes)
                    sender.execute {
                        try {
                            writeFrame(target.output, status(), bytes)
                            target.output.flush()
                            if (connection === target && target.sentFrame.compareAndSet(false, true)) {
                                networkState = "Linuxへ映像を送信中"
                            }
                        } catch (e: IOException) {
                            Log.w(TAG, "フレーム送信失敗", e)
                            try { target.socket.close() } catch (closeError: IOException) { Log.w(TAG, "切断失敗", closeError) }
                        } finally { sending.set(false) }
                    }
                }
            }
        }, handler)
        try {
            @Suppress("DEPRECATION")
            camera.createCaptureSession(listOf(newReader.surface), object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(configured: CameraCaptureSession) {
                    if (!running.get() || generation != current) { configured.close(); return }
                    session = configured
                    cameraState = "カメラの撮影開始待ち"
                    applyCaptureMode()
                }
                override fun onConfigureFailed(configured: CameraCaptureSession) {
                    configured.close()
                    cameraFailure("カメラセッション作成失敗")
                }
            }, handler)
        } catch (e: CameraAccessException) {
            cameraFailure("カメラセッション作成失敗", e)
        }
    }

    private fun request(): CaptureRequest {
        val camera = requireNotNull(device)
        val surface = requireNotNull(reader).surface
        val builder = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
        builder.addTarget(surface)
        builder.set(CaptureRequest.JPEG_QUALITY, quality.toByte())
        val width = (sensor.width() / zoom).toInt().coerceAtLeast(1)
        val height = (sensor.height() / zoom).toInt().coerceAtLeast(1)
        val x = sensor.left + ((sensor.width() - width) * panX).toInt()
        val y = sensor.top + ((sensor.height() - height) * panY).toInt()
        builder.set(CaptureRequest.SCALER_CROP_REGION, Rect(x, y, x + width, y + height))
        if (fps > 5) {
            val ranges = characteristics.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES).orEmpty()
            val closest: Range<Int>? = ranges.minByOrNull {
                kotlin.math.abs(it.upper - fps) * 2 + kotlin.math.abs(it.lower - fps)
            }
            if (closest != null) builder.set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, closest)
        }
        return builder.build()
    }

    private fun applyCaptureMode() {
        handler.removeCallbacks(tick)
        val current = session ?: return
        try {
            current.stopRepeating()
            if (fps <= 5) handler.post(tick)
            else current.setRepeatingRequest(request(), null, handler)
        } catch (e: CameraAccessException) {
            cameraFailure("撮影モード変更失敗", e)
        } catch (e: IllegalStateException) {
            cameraFailure("撮影セッションが無効", e)
        }
    }

    private fun captureOnce() {
        try { session?.capture(request(), null, handler) }
        catch (e: CameraAccessException) { cameraFailure("撮影失敗", e) }
        catch (e: IllegalStateException) { cameraFailure("撮影セッションが無効", e) }
    }

    private fun networkLoop() {
        var lastFailure: String? = null
        var lastGeneration = reconnectGeneration.get()
        while (running.get()) {
            val attemptGeneration = reconnectGeneration.get()
            if (attemptGeneration != lastGeneration) {
                lastFailure = null
                lastGeneration = attemptGeneration
            }
            try {
                val configured = getSharedPreferences("network", MODE_PRIVATE)
                    .getString("monitor_address", "").orEmpty()
                val server = if (configured.isEmpty()) {
                    networkState = lastFailure ?: "Linuxを自動探索中（UDP 50000）"
                    discover() ?: continue
                } else {
                    parseMonitorAddress(configured) ?: throw IOException("接続先のIPv4アドレスが不正です")
                }
                networkState = lastFailure ?: "Linuxに接続中（TCP 50001）"
                val connection = Socket()
                socket = connection
                connection.tcpNoDelay = true
                connection.connect(InetSocketAddress(server, 50001), 5000)
                val stream = DataOutputStream(connection.getOutputStream())
                val list = sizes.joinToString(",") { "${it.width}x${it.height}" }
                val maxZoom = characteristics.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM) ?: 1f
                stream.write("CAPS SIZES=$list MAX_ZOOM=$maxZoom\n".toByteArray(Charsets.UTF_8))
                stream.flush()
                this.connection = Connection(connection, stream)
                lastFailure = null
                networkState = "Linuxに接続済み（映像送信待ち）"
                val input = connection.getInputStream().bufferedReader(Charsets.UTF_8)
                while (running.get()) {
                    val line = readCommand(input) ?: break
                    handler.post { command(line) }
                }
                if (running.get()) networkState = "Linuxとの接続が切断されました。再接続します"
            } catch (e: IOException) {
                if (running.get() && reconnectGeneration.get() == attemptGeneration) {
                    lastFailure = connectionErrorMessage(e)
                    networkState = lastFailure
                    Log.w(TAG, "接続失敗、再探索します", e)
                }
            } finally {
                connection = null
                try { socket?.close() } catch (e: IOException) { Log.w(TAG, "接続終了失敗", e) }
                socket = null
            }
            if (running.get() && reconnectGeneration.get() == attemptGeneration) {
                try { Thread.sleep(2000) } catch (_: InterruptedException) { Thread.currentThread().interrupt(); return }
            }
        }
    }

    private fun readCommand(input: BufferedReader): String? {
        val line = StringBuilder()
        while (true) {
            val char = input.read()
            if (char == -1) return if (line.isEmpty()) null else throw IOException("コマンドが途中で終了")
            if (char == '\n'.code) return line.toString()
            if (line.length >= 512) throw IOException("コマンドが長すぎます")
            line.append(char.toChar())
        }
    }

    private fun discover(): InetAddress? {
        DatagramSocket().use { udp ->
            discoverySocket = udp
            try {
                udp.broadcast = true
                udp.soTimeout = 2000
                val hello = "INTERCOM_HELLO".toByteArray(Charsets.UTF_8)
                while (running.get()) {
                    if (!getSharedPreferences("network", MODE_PRIVATE)
                            .getString("monitor_address", "").isNullOrEmpty()) return null
                    udp.send(DatagramPacket(hello, hello.size, InetAddress.getByName("255.255.255.255"), 50000))
                    val data = ByteArray(128)
                    val response = DatagramPacket(data, data.size)
                    try {
                        udp.receive(response)
                        if (String(data, 0, response.length, Charsets.UTF_8) == "INTERCOM_ACK 50001") return response.address
                    } catch (_: SocketTimeoutException) { }
                }
            } finally {
                discoverySocket = null
            }
        }
        return null
    }

    private fun command(line: String) {
        val parts = line.trim().split(Regex("\\s+"))
        val valid = when (parts.firstOrNull()) {
            "RES" -> if (parts.size == 3) {
                val w = parts[1].toIntOrNull()
                val h = parts[2].toIntOrNull()
                val newSize = sizes.firstOrNull { it.width == w && it.height == h }
                if (newSize != null && newSize != resolution) { resolution = newSize; configure() }
                newSize != null
            } else false
            "QUALITY" -> if (parts.size == 2) {
                val value = parts[1].toIntOrNull()
                if (value != null && value in 1..100) { quality = value; applyCaptureMode(); true } else false
            } else false
            "FPS" -> if (parts.size == 2) {
                val value = parts[1].toIntOrNull()
                if (value != null && value in 1..30) { fps = value; applyCaptureMode(); true } else false
            } else false
            "CROP" -> if (parts.size == 4) {
                val z = parts[1].toFloatOrNull()
                val x = parts[2].toFloatOrNull()
                val y = parts[3].toFloatOrNull()
                val max = characteristics.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM) ?: 1f
                if (z != null && x != null && y != null && z.isFinite() && x.isFinite() && y.isFinite()) {
                    zoom = z.coerceIn(1f, max)
                    panX = x.coerceIn(0f, 1f)
                    panY = y.coerceIn(0f, 1f)
                    applyCaptureMode()
                    true
                } else false
            } else false
            else -> false
        }
        if (!valid) Log.w(TAG, "無効なコマンド: $line")
    }

    private fun status(): Status {
        val battery = registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val level = battery?.getIntExtra(BatteryManager.EXTRA_LEVEL, 0) ?: 0
        val scale = battery?.getIntExtra(BatteryManager.EXTRA_SCALE, 100) ?: 100
        val charging = when (battery?.getIntExtra(BatteryManager.EXTRA_STATUS, -1)) {
            BatteryManager.BATTERY_STATUS_CHARGING -> 1
            BatteryManager.BATTERY_STATUS_FULL -> 2
            else -> 0
        }
        val temp = (battery?.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0) ?: 0) / 10
        val wifi = applicationContext.getSystemService(WIFI_SERVICE) as WifiManager
        @Suppress("DEPRECATION")
        val signal = WifiManager.calculateSignalLevel(wifi.connectionInfo.rssi, 5)
        @Suppress("DEPRECATION")
        val version = packageManager.getPackageInfo(packageName, 0).versionCode.coerceIn(0, 65535)
        return Status((level * 100 / scale.coerceAtLeast(1)).coerceIn(0, 100), charging,
            temp.coerceIn(-128, 127), signal.coerceIn(0, 4), version, UpdateChecker.pendingFile(this).isFile)
    }

    override fun onDestroy() {
        running.set(false)
        active = false
        discoverySocket?.close()
        try { socket?.close() } catch (e: IOException) { Log.w(TAG, "接続終了失敗", e) }
        updates.shutdownNow()
        handler.post {
            handler.removeCallbacks(tick)
            session?.close()
            device?.close()
            reader?.close()
            sender.shutdownNow()
            worker.quitSafely()
        }
        if (wakeLock.isHeld) wakeLock.release()
        if (wifiLock.isHeld) wifiLock.release()
        if (!cameraFailed) cameraState = "カメラは停止中"
        networkState = "接続は停止中"
        super.onDestroy()
    }

    companion object {
        private const val TAG = "IntercomCamera"
        const val ACTION_RECONNECT = "jp.intercommonitor.camera.RECONNECT"
        @Volatile var active = false
            private set
        @Volatile var cameraState = "カメラは停止中"
            private set
        @Volatile var networkState = "接続は停止中"
            private set
    }
}
