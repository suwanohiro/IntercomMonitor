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
import java.io.ByteArrayOutputStream
import java.io.DataOutputStream
import java.io.IOException
import java.net.InetSocketAddress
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
    @Volatile private var monitors: MonitorHub? = null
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
            restartNetworking()
            updates.scheduleWithFixedDelay({
                UpdateChecker.requestCheck(applicationContext)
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
            restartNetworking()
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
                val target = monitors
                if (target != null && sending.compareAndSet(false, true)) {
                    val buffer = it.planes[0].buffer
                    val bytes = ByteArray(buffer.remaining())
                    buffer.get(bytes)
                    sender.execute {
                        try {
                            val packet = ByteArrayOutputStream(bytes.size + 11)
                            writeFrame(DataOutputStream(packet), status(), bytes)
                            target.broadcast(packet.toByteArray())
                        } catch (e: IOException) {
                            Log.w(TAG, "フレームの準備に失敗", e)
                            networkState = "フレームの準備に失敗: ${e.message}"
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

    private fun restartNetworking() {
        val generation = reconnectGeneration.incrementAndGet()
        monitors?.stop()
        monitors = null
        if (!running.get() || !::characteristics.isInitialized) return
        val preferences = getSharedPreferences("network", MODE_PRIVATE)
        val discoveryPort = preferences.getInt("discovery_port", DEFAULT_DISCOVERY_PORT)
        val streamPort = preferences.getInt("stream_port", DEFAULT_STREAM_PORT)
        val addresses = parseMonitorAddresses(preferences.getString("monitor_address", "").orEmpty())
        if (discoveryPort !in 1..65535 || streamPort !in 1..65535 || addresses == null) {
            networkState = "接続先またはポート設定が不正です"
            return
        }
        val list = sizes.joinToString(",") { "${it.width}x${it.height}" }
        val maxZoom = characteristics.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM) ?: 1f
        val caps = "CAPS SIZES=$list MAX_ZOOM=$maxZoom\n"
        monitors = MonitorHub(
            discoveryPort, streamPort, addresses.map { InetSocketAddress(it, streamPort) }, caps,
            onCommand = { line ->
                handler.post {
                    if (reconnectGeneration.get() == generation) command(line)
                }
            },
            onStatus = { state ->
                if (reconnectGeneration.get() == generation) networkState = state
            },
            onError = { message, error ->
                Log.w(TAG, message, error)
                if (reconnectGeneration.get() == generation) {
                    networkState = "$message: ${connectionErrorMessage(error)}"
                }
            }
        ).also { it.start() }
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
        reconnectGeneration.incrementAndGet()
        monitors?.stop()
        monitors = null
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
