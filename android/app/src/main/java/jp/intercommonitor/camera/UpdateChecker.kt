package jp.intercommonitor.camera

import android.content.Context
import android.content.pm.PackageManager
import android.util.Log
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors

object UpdateChecker {
    private const val API = "https://api.github.com/repos/suwanohiro/IntercomMonitor/releases/latest"
    private const val MAX_APK = 100L * 1024 * 1024
    private val executor = Executors.newSingleThreadExecutor()

    @Volatile var checking = false
        private set
    @Volatile var status = "更新は未確認です"
        private set

    fun pendingFile(context: Context): File = File(context.filesDir, "updates/intercom-camera.apk")

    @Synchronized
    fun requestCheck(context: Context) {
        if (checking) return
        checking = true
        status = "更新を確認・ダウンロード中"
        val appContext = context.applicationContext
        executor.execute {
            try {
                status = if (check(appContext)) {
                    "新しいAPKをダウンロードしました。「更新を適用」を押してください"
                } else {
                    "Androidアプリは最新です"
                }
            } catch (e: IOException) {
                reportFailure(e)
            } catch (e: JSONException) {
                reportFailure(e)
            } catch (e: PackageManager.NameNotFoundException) {
                reportFailure(e)
            } catch (e: SecurityException) {
                reportFailure(e)
            } finally {
                checking = false
            }
        }
    }

    private fun reportFailure(error: Exception) {
        Log.e("IntercomCamera", "更新確認に失敗", error)
        status = "更新に失敗: ${error.message ?: error.javaClass.simpleName}"
    }

    private fun check(context: Context): Boolean {
        val metadata = request(API).use { it.bufferedReader().readText() }
        val assets = JSONObject(metadata).getJSONArray("assets")
        val asset = (0 until assets.length()).map { assets.getJSONObject(it) }
            .firstOrNull { it.getString("name") == "intercom-camera.apk" }
            ?: throw IOException("ReleaseにAPKがありません")
        if (asset.getLong("size") !in 1..MAX_APK) throw IOException("APKのサイズが不正です")
        val folder = pendingFile(context).parentFile ?: throw IOException("更新先がありません")
        if (!folder.exists() && !folder.mkdirs()) throw IOException("更新先を作成できません")
        val tmp = File(folder, "intercom-camera.download.apk")
        try {
            request(asset.getString("browser_download_url")).use { input ->
                tmp.outputStream().use { out ->
                    val buffer = ByteArray(16384)
                    var total = 0L
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) break
                        total += read
                        if (total > MAX_APK) throw IOException("APKが大きすぎます")
                        out.write(buffer, 0, read)
                    }
                    if (total != asset.getLong("size")) throw IOException("APKのダウンロードが不完全です")
                    out.fd.sync()
                }
            }
            val pm = context.packageManager
            val flags = PackageManager.GET_SIGNING_CERTIFICATES
            @Suppress("DEPRECATION")
            val current = pm.getPackageInfo(context.packageName, flags)
            @Suppress("DEPRECATION")
            val candidate = pm.getPackageArchiveInfo(tmp.absolutePath, flags)
                ?: throw IOException("APKを読み取れません")
            if (candidate.packageName != context.packageName) throw IOException("APKのパッケージ名が異なります")
            if (candidate.longVersionCode <= current.longVersionCode) {
                val old = pendingFile(context)
                if (old.exists() && !old.delete()) throw IOException("適用済みAPKを削除できません")
                return false
            }
            val currentSigners = current.signingInfo?.apkContentsSigners?.toSet()
            val candidateSigners = candidate.signingInfo?.apkContentsSigners?.toSet()
            if (currentSigners.isNullOrEmpty() || currentSigners != candidateSigners) {
                throw IOException("APKの署名が現在のアプリと一致しません")
            }
            if (!tmp.renameTo(pendingFile(context))) throw IOException("APKを保存できません")
            return true
        } finally {
            if (tmp.exists() && !tmp.delete()) android.util.Log.w("IntercomCamera", "一時APKを削除できません")
        }
    }

    private fun request(url: String): java.io.InputStream {
        if (!url.startsWith("https://")) throw IOException("HTTPS以外のURLは使用できません")
        val connection = URL(url).openConnection() as HttpURLConnection
        connection.connectTimeout = 15000
        connection.readTimeout = 30000
        connection.setRequestProperty("User-Agent", "IntercomCamera")
        connection.setRequestProperty("Accept", "application/vnd.github+json")
        if (connection.responseCode != 200) throw IOException("更新サーバー HTTP ${connection.responseCode}")
        return connection.inputStream
    }
}
