package jp.intercommonitor.camera

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.core.content.FileProvider

class MainActivity : Activity() {
    private lateinit var status: TextView
    private lateinit var updateStatus: TextView
    private lateinit var checkUpdate: Button
    private val handler = Handler(Looper.getMainLooper())
    private val refreshStatus = object : Runnable {
        override fun run() {
            val warning = when {
                checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED ->
                    "\nカメラ権限が必要です"
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                    checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED ->
                    "\n通知が許可されていません"
                else -> ""
            }
            status.text = getString(
                R.string.service_status,
                CameraStreamService.cameraState,
                CameraStreamService.networkState,
                warning
            )
            updateStatus.text = UpdateChecker.status + if (UpdateChecker.pendingFile(this@MainActivity).isFile) {
                "\n適用待ちのAPKがあります"
            } else {
                ""
            }
            checkUpdate.isEnabled = !UpdateChecker.checking
            handler.postDelayed(this, 1000)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        status = TextView(this)
        updateStatus = TextView(this)
        @Suppress("DEPRECATION")
        val version = packageManager.getPackageInfo(packageName, 0).versionName ?: "取得できません"
        checkUpdate = Button(this).apply {
            text = "更新を確認・ダウンロード"
            setOnClickListener { UpdateChecker.requestCheck(this@MainActivity) }
        }
        val address = EditText(this).apply {
            hint = "LinuxのIPv4アドレス（空欄は自動検出）"
            inputType = android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_VARIATION_URI
            setText(getSharedPreferences("network", MODE_PRIVATE).getString("monitor_address", ""))
        }
        val saveAddress = Button(this).apply {
            text = "接続先を設定"
            setOnClickListener {
                val value = address.text.toString().trim()
                if (value.isNotEmpty() && parseMonitorAddress(value) == null) {
                    address.error = "LinuxのIPv4アドレスを入力してください"
                } else {
                    getSharedPreferences("network", MODE_PRIVATE).edit()
                        .putString("monitor_address", value).apply()
                    address.error = null
                    if (CameraStreamService.active) {
                        startService(Intent(this@MainActivity, CameraStreamService::class.java)
                            .setAction(CameraStreamService.ACTION_RECONNECT))
                    }
                }
            }
        }
        val update = Button(this).apply {
            text = "更新を適用"
            setOnClickListener {
                val file = UpdateChecker.pendingFile(this@MainActivity)
                if (!file.isFile) {
                    Toast.makeText(this@MainActivity, "ダウンロード済みの更新はありません", Toast.LENGTH_SHORT).show()
                } else if (Build.VERSION.SDK_INT >= 26 && !packageManager.canRequestPackageInstalls()) {
                    startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName")))
                } else {
                    val uri = FileProvider.getUriForFile(this@MainActivity, "$packageName.files", file)
                    startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive")
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
                }
            }
        }
        setContentView(ScrollView(this).apply {
            addView(LinearLayout(this@MainActivity).apply {
                orientation = LinearLayout.VERTICAL
                addView(TextView(this@MainActivity).apply { text = "Android バージョン $version" })
                addView(status)
                addView(address)
                addView(saveAddress)
                addView(updateStatus)
                addView(checkUpdate)
                addView(update)
            })
        })
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.CAMERA), 1)
        } else {
            startCamera()
        }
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
}
