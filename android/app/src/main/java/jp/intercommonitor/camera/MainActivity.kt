package jp.intercommonitor.camera

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : Activity() {
    private lateinit var cameraStatus: TextView
    private lateinit var networkStatus: TextView
    private lateinit var permissionStatus: TextView
    private lateinit var updateStatus: TextView
    private lateinit var checkUpdate: Button
    private lateinit var homePage: ScrollView
    private lateinit var settingsPage: ScrollView
    private lateinit var homeTab: Button
    private lateinit var settingsTab: Button
    private var selectedTab = 0
    private val handler = Handler(Looper.getMainLooper())
    private val refreshStatus = object : Runnable {
        override fun run() {
            val warning = when {
                checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED ->
                    "カメラ権限が必要です"
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                    checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED ->
                    "通知が許可されていません"
                else -> ""
            }
            cameraStatus.text = CameraStreamService.cameraState
            networkStatus.text = CameraStreamService.networkState
            permissionStatus.text = warning
            permissionStatus.visibility = if (warning.isEmpty()) View.GONE else View.VISIBLE
            updateStatus.text = UpdateChecker.status + if (UpdateChecker.pendingFile(this@MainActivity).isFile) {
                "\n適用待ちのAPKがあります"
            } else {
                ""
            }
            checkUpdate.isEnabled = !UpdateChecker.checking
            handler.postDelayed(this, 1000)
        }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density + 0.5f).toInt()

    private fun rounded(color: Int, radius: Int = 12, stroke: Int? = null) =
        GradientDrawable().apply {
            setColor(color)
            cornerRadius = dp(radius).toFloat()
            if (stroke != null) setStroke(dp(1), stroke)
        }

    private fun label(text: String, size: Float, color: Int = TEXT, bold: Boolean = false) =
        TextView(this).apply {
            this.text = text
            textSize = size
            setTextColor(color)
            if (bold) setTypeface(typeface, Typeface.BOLD)
            setLineSpacing(dp(3).toFloat(), 1f)
        }

    private fun column() = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }

    private fun LinearLayout.addSpaced(view: View, top: Int = 0) {
        addView(view, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { topMargin = dp(top) })
    }

    private fun card(title: String, subtitle: String, content: LinearLayout.() -> Unit): LinearLayout =
        column().apply {
            background = rounded(SURFACE, stroke = BORDER)
            elevation = dp(2).toFloat()
            setPadding(dp(20), dp(18), dp(20), dp(20))
            addSpaced(label(title, 19f, TEXT, true))
            addSpaced(label(subtitle, 13f, MUTED), 4)
            content()
        }

    private fun action(text: String, primary: Boolean = false, listener: () -> Unit): Button =
        Button(this, null, android.R.attr.borderlessButtonStyle).apply {
            this.text = text
            isAllCaps = false
            textSize = 15f
            setTypeface(typeface, Typeface.BOLD)
            setTextColor(ColorStateList(
                arrayOf(intArrayOf(-android.R.attr.state_enabled), intArrayOf()),
                intArrayOf(MUTED, Color.WHITE)
            ))
            minHeight = dp(48)
            setPadding(dp(16), dp(8), dp(16), dp(8))
            background = RippleDrawable(
                ColorStateList.valueOf(Color.argb(70, 255, 255, 255)),
                rounded(if (primary) BLUE else BUTTON, 8, if (primary) null else BORDER),
                null
            )
            setOnClickListener { listener() }
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = false
            isAppearanceLightNavigationBars = false
            show(WindowInsetsCompat.Type.systemBars())
        }
        @Suppress("DEPRECATION")
        val version = packageManager.getPackageInfo(packageName, 0).versionName ?: "取得できません"

        cameraStatus = label("", 16f, TEXT, true)
        networkStatus = label("", 16f, TEXT, true)
        permissionStatus = label("", 14f, WARNING, true)
        updateStatus = label("", 15f)
        checkUpdate = action("更新を確認・ダウンロード", primary = true) {
            UpdateChecker.requestCheck(this)
        }

        val address = EditText(this).apply {
            hint = "例: 192.168.1.10, 192.168.1.11"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            setSingleLine(true)
            textSize = 16f
            setTextColor(TEXT)
            setHintTextColor(MUTED)
            background = rounded(INPUT, 8, BORDER)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            minHeight = dp(52)
            setText(getSharedPreferences("network", MODE_PRIVATE).getString("monitor_address", ""))
        }
        fun portInput(key: String, default: Int) = EditText(this).apply {
            inputType = InputType.TYPE_CLASS_NUMBER
            setSingleLine(true)
            textSize = 16f
            setTextColor(TEXT)
            setHintTextColor(MUTED)
            background = rounded(INPUT, 8, BORDER)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            minHeight = dp(52)
            setText(getSharedPreferences("network", MODE_PRIVATE).getInt(key, default).toString())
        }
        val discoveryPort = portInput("discovery_port", DEFAULT_DISCOVERY_PORT)
        val streamPort = portInput("stream_port", DEFAULT_STREAM_PORT)
        val saveAddress = action("接続先を設定") {
            val value = address.text.toString().trim()
            val discovery = parsePort(discoveryPort.text.toString())
            val stream = parsePort(streamPort.text.toString())
            val addresses = parseMonitorAddresses(value)
            address.error = if (addresses == null) "IPv4アドレスをカンマ区切りで入力してください" else null
            discoveryPort.error = if (discovery == null) "1〜65535を入力してください" else null
            streamPort.error = if (stream == null) "1〜65535を入力してください" else null
            if (addresses == null || discovery == null || stream == null) {
                Toast.makeText(this, "接続設定を確認してください", Toast.LENGTH_SHORT).show()
            } else {
                getSharedPreferences("network", MODE_PRIVATE).edit()
                    .putString("monitor_address", value)
                    .putInt("discovery_port", discovery)
                    .putInt("stream_port", stream)
                    .apply()
                if (CameraStreamService.active) {
                    startService(Intent(this, CameraStreamService::class.java)
                        .setAction(CameraStreamService.ACTION_RECONNECT))
                }
                Toast.makeText(this, "接続先を保存しました", Toast.LENGTH_SHORT).show()
            }
        }
        val update = action("更新を適用") {
            val file = UpdateChecker.pendingFile(this)
            if (!file.isFile) {
                Toast.makeText(this, "ダウンロード済みの更新はありません", Toast.LENGTH_SHORT).show()
            } else if (Build.VERSION.SDK_INT >= 26 && !packageManager.canRequestPackageInstalls()) {
                startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName")))
            } else {
                val uri = FileProvider.getUriForFile(this, "$packageName.files", file)
                startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive")
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
            }
        }

        val root = column().apply { setBackgroundColor(BACKGROUND) }
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime()
            )
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            insets
        }
        root.addSpaced(column().apply {
            setBackgroundColor(HEADER)
            setPadding(dp(20), dp(14), dp(20), dp(14))
            addSpaced(label("INTERCOM MONITOR", 12f, ACCENT, true))
            addSpaced(label("カメラ", 24f, TEXT, true), 2)
        })
        fun page() = ScrollView(this).apply {
            isFillViewport = true
            clipToPadding = false
            setPadding(dp(16), dp(16), dp(16), dp(24))
        }
        homePage = page()
        settingsPage = page()
        val pages = FrameLayout(this).apply {
            addView(homePage)
            addView(settingsPage)
        }
        root.addView(pages, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f
        ))
        homePage.addView(column().apply {
            gravity = Gravity.CENTER_HORIZONTAL
            addSpaced(card("稼働状況", "カメラとLinuxへの接続状態") {
                addSpaced(label("カメラ", 13f, ACCENT, true), 18)
                addSpaced(cameraStatus, 4)
                addSpaced(label("Linux接続", 13f, ACCENT, true), 16)
                addSpaced(networkStatus, 4)
                addSpaced(permissionStatus, 12)
            })
        })
        settingsPage.addView(column().apply {
            gravity = Gravity.CENTER_HORIZONTAL
            addSpaced(card("接続先", "空欄の場合は視聴端末を自動検出します") {
                addSpaced(label("視聴端末のIPv4アドレス（複数はカンマ区切り）", 14f, TEXT, true), 18)
                addSpaced(address, 8)
                addSpaced(label("自動検出 UDPポート", 14f, TEXT, true), 16)
                addSpaced(discoveryPort, 8)
                addSpaced(label("映像 TCPポート", 14f, TEXT, true), 16)
                addSpaced(streamPort, 8)
                addSpaced(saveAddress, 12)
            })
            addSpaced(card("ソフトウェア更新", "Android バージョン $version") {
                addSpaced(updateStatus, 18)
                addSpaced(checkUpdate, 16)
                addSpaced(update, 10)
            }, 16)
        })
        homeTab = action("ホーム") { selectTab(0) }
        settingsTab = action("設定") { selectTab(1) }
        root.addSpaced(LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setBackgroundColor(HEADER)
            setPadding(dp(8), dp(6), dp(8), dp(6))
            addView(homeTab, LinearLayout.LayoutParams(0, dp(52), 1f))
            addView(settingsTab, LinearLayout.LayoutParams(0, dp(52), 1f))
        })
        selectTab(savedInstanceState?.getInt("selected_tab") ?: 0)
        setContentView(root)
        ViewCompat.requestApplyInsets(root)

        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.CAMERA), 1)
        } else {
            startCamera()
        }
    }

    private fun selectTab(tab: Int) {
        selectedTab = tab
        homePage.visibility = if (tab == 0) View.VISIBLE else View.GONE
        settingsPage.visibility = if (tab == 1) View.VISIBLE else View.GONE
        homeTab.isSelected = tab == 0
        settingsTab.isSelected = tab == 1
        homeTab.alpha = if (tab == 0) 1f else 0.65f
        settingsTab.alpha = if (tab == 1) 1f else 0.65f
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putInt("selected_tab", selectedTab)
        super.onSaveInstanceState(outState)
    }

    override fun onResume() {
        super.onResume()
        handler.post(refreshStatus)
    }

    override fun onPause() {
        handler.removeCallbacks(refreshStatus)
        super.onPause()
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, results: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, results)
        if (requestCode == 1) {
            if (results.firstOrNull() == PackageManager.PERMISSION_GRANTED) startCamera()
        } else if (requestCode == 2) {
            startCameraService()
        }
    }

    private fun startCamera() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 2)
            return
        }
        startCameraService()
    }

    private fun startCameraService() {
        startForegroundService(Intent(this, CameraStreamService::class.java))
    }

    private companion object {
        val BACKGROUND = Color.rgb(30, 30, 30)
        val HEADER = Color.rgb(37, 37, 38)
        val SURFACE = Color.rgb(37, 37, 38)
        val INPUT = Color.rgb(60, 60, 60)
        val BUTTON = Color.rgb(55, 55, 61)
        val BORDER = Color.rgb(75, 75, 80)
        val BLUE = Color.rgb(0, 120, 212)
        val ACCENT = Color.rgb(117, 190, 255)
        val TEXT = Color.rgb(240, 240, 240)
        val MUTED = Color.rgb(180, 180, 180)
        val WARNING = Color.rgb(255, 190, 100)
    }
}
