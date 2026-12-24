package jp.intercommonitor.viewer

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.wifi.WifiManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

class ViewerActivity : Activity() {
    private lateinit var image: ImageView
    private lateinit var status: TextView
    private val handler = Handler(Looper.getMainLooper())
    private val generation = AtomicInteger()
    private val pending = AtomicReference<DisplayFrame?>()
    private val scheduled = AtomicBoolean(false)
    private var server: ViewerServer? = null
    private var multicastLock: WifiManager.MulticastLock? = null
    private var connectionState = "カメラの接続待ち"
    private data class DisplayFrame(val generation: Int, val bitmap: Bitmap, val frame: ViewerFrame)
    private val deliver = object : Runnable {
        override fun run() {
            val current = pending.getAndSet(null)
            if (current != null && current.generation == generation.get()) {
                image.setImageBitmap(current.bitmap)
                val frame = current.frame
                val charging = when (frame.charging) {
                    1 -> "充電中"
                    2 -> "満充電"
                    else -> "放電中"
                }
                status.text = "$connectionState\n電池 ${frame.battery}%（$charging）  ${frame.temperature}℃  Wi-Fi ${frame.wifi}/4\n" +
                    "カメラ v${displayVersion(frame.version)}" + if (frame.update) "  更新あり" else ""
            }
            scheduled.set(false)
            if (pending.get() != null && scheduled.compareAndSet(false, true)) handler.post(this)
        }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density + 0.5f).toInt()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = false
            isAppearanceLightNavigationBars = false
            show(WindowInsetsCompat.Type.systemBars())
        }
        val root = FrameLayout(this).apply { setBackgroundColor(Color.BLACK) }
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            insets
        }
        image = ImageView(this).apply { scaleType = ImageView.ScaleType.FIT_XY }
        root.addView(image, FrameLayout.LayoutParams(-1, -1))
        status = TextView(this).apply {
            setTextColor(Color.WHITE)
            setTypeface(typeface, Typeface.BOLD)
            textSize = getPreferences(MODE_PRIVATE).getInt("font_size", 18).toFloat()
            setPadding(dp(12), dp(10), dp(12), dp(10))
            background = GradientDrawable().apply {
                setColor(Color.argb(160, 0, 0, 0))
                cornerRadius = dp(8).toFloat()
            }
            text = connectionState
        }
        root.addView(status, FrameLayout.LayoutParams(-2, -2, Gravity.TOP or Gravity.START).apply {
            setMargins(dp(10), dp(10), dp(110), 0)
        })
        val settings = Button(this).apply {
            text = "設定"
            isAllCaps = false
            setTextColor(Color.WHITE)
            background = GradientDrawable().apply {
                setColor(Color.rgb(0, 120, 212))
                cornerRadius = dp(8).toFloat()
            }
            setOnClickListener { showSettings() }
        }
        root.addView(settings, FrameLayout.LayoutParams(dp(88), dp(48), Gravity.TOP or Gravity.END).apply {
            setMargins(0, dp(10), dp(10), 0)
        })
        setContentView(root)
        ViewCompat.requestApplyInsets(root)
    }

    override fun onResume() {
        super.onResume()
        startServer()
    }

    override fun onPause() {
        stopServer()
        super.onPause()
    }

    private fun stopServer() {
        generation.incrementAndGet()
        server?.stop()
        server = null
        multicastLock?.let { if (it.isHeld) it.release() }
        multicastLock = null
        pending.set(null)
        image.setImageDrawable(null)
    }

    private fun startServer() {
        stopServer()
        val current = generation.get()
        val prefs = getPreferences(MODE_PRIVATE)
        val discovery = prefs.getInt("discovery_port", 50000)
        val stream = prefs.getInt("stream_port", 50001)
        try {
            val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
            multicastLock = wifi.createMulticastLock("IntercomViewer").apply {
                setReferenceCounted(false)
                acquire()
            }
            server = ViewerServer(discovery, stream, onState = { state ->
                handler.post {
                    if (generation.get() == current) {
                        connectionState = state
                        status.text = state
                        if (state.startsWith("接続エラー") || state.startsWith("カメラの接続待ち")) {
                            image.setImageDrawable(null)
                        }
                    }
                }
            }, onFrame = { frame ->
                val bitmap = BitmapFactory.decodeByteArray(frame.jpeg, 0, frame.jpeg.size)
                if (bitmap == null) {
                    handler.post {
                        if (generation.get() == current) status.text = "JPEGを読み取れません"
                    }
                } else if (generation.get() == current) {
                    pending.set(DisplayFrame(current, bitmap, frame))
                    if (scheduled.compareAndSet(false, true)) handler.post(deliver)
                }
            }).also { it.start() }
        } catch (e: IOException) {
            status.text = "ポートを開けません: ${e.message}"
            multicastLock?.let { if (it.isHeld) it.release() }
            multicastLock = null
        } catch (e: SecurityException) {
            status.text = "ネットワークを利用できません: ${e.message}"
            multicastLock?.let { if (it.isHeld) it.release() }
            multicastLock = null
        }
    }

    private fun showSettings() {
        val prefs = getPreferences(MODE_PRIVATE)
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(24), dp(8), dp(24), dp(8))
        }
        fun number(label: String, key: String, default: Int): EditText {
            content.addView(TextView(this).apply {
                text = label
                setTextColor(Color.LTGRAY)
                textSize = 15f
                setPadding(0, dp(12), 0, dp(4))
            })
            return EditText(this).apply {
                inputType = InputType.TYPE_CLASS_NUMBER
                setSingleLine(true)
                setText(prefs.getInt(key, default).toString())
                content.addView(this)
            }
        }
        val discovery = number("自動検出 UDPポート", "discovery_port", 50000)
        val stream = number("映像 TCPポート", "stream_port", 50001)
        val font = number("ステータス文字サイズ（12〜48）", "font_size", 18)
        content.addView(TextView(this).apply {
            text = "カメラ側と同じポートを設定してください。視聴中は画面を消灯しません。"
            setTextColor(Color.LTGRAY)
            setPadding(0, dp(16), 0, 0)
        })
        val dialog = AlertDialog.Builder(this).setTitle("視聴設定").setView(content)
            .setNegativeButton("キャンセル", null).setPositiveButton("適用", null).create()
        dialog.setOnShowListener {
            dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
                val udp = discovery.text.toString().toIntOrNull()
                val tcp = stream.text.toString().toIntOrNull()
                val size = font.text.toString().toIntOrNull()
                discovery.error = if (udp == null || udp !in 1..65535) "1〜65535を入力してください" else null
                stream.error = if (tcp == null || tcp !in 1..65535) "1〜65535を入力してください" else null
                font.error = if (size == null || size !in 12..48) "12〜48を入力してください" else null
                if (udp != null && udp in 1..65535 && tcp != null && tcp in 1..65535 &&
                    size != null && size in 12..48) {
                    prefs.edit().putInt("discovery_port", udp).putInt("stream_port", tcp)
                        .putInt("font_size", size).apply()
                    status.textSize = size.toFloat()
                    dialog.dismiss()
                    startServer()
                }
            }
        }
        dialog.show()
    }
}
