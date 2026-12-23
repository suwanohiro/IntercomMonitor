package jp.intercommonitor.camera

import java.io.IOException
import java.net.ConnectException
import java.net.SocketTimeoutException

fun connectionErrorMessage(error: IOException): String = when (error) {
    is SocketTimeoutException ->
        "Linuxから応答がありません。IPアドレスとTCP 50001の待受・ファイアウォールを確認してください"
    is ConnectException ->
        "Linuxに接続できません。LinuxモニターとTCP 50001の待受を確認してください"
    else -> "Linuxとの通信に失敗しました: ${error.message ?: error.javaClass.simpleName}"
}
