package jp.intercommonitor.viewer

import java.io.DataInputStream
import java.io.IOException

internal data class ViewerFrame(
    val battery: Int,
    val charging: Int,
    val temperature: Int,
    val wifi: Int,
    val version: Int,
    val update: Boolean,
    val jpeg: ByteArray
)

internal fun readCaps(input: DataInputStream) {
    val line = StringBuilder()
    while (true) {
        val byte = input.readUnsignedByte()
        if (byte == 10) break
        if (line.length >= 8192) throw IOException("CAPSが長すぎます")
        line.append(byte.toChar())
    }
    if (!line.startsWith("CAPS ") || !line.contains("SIZES=") || !line.contains("MAX_ZOOM=")) {
        throw IOException("カメラ情報が不正です")
    }
}

internal fun readFrame(input: DataInputStream): ViewerFrame {
    val battery = input.readUnsignedByte()
    val charging = input.readUnsignedByte()
    val temperature = input.readByte().toInt()
    val wifi = input.readUnsignedByte()
    val version = input.readUnsignedShort()
    val update = input.readUnsignedByte()
    val size = input.readInt()
    if (battery > 100 || charging > 2 || wifi > 4 || update > 1 || size !in 1..16 * 1024 * 1024) {
        throw IOException("映像ヘッダーが不正です")
    }
    val jpeg = ByteArray(size)
    input.readFully(jpeg)
    return ViewerFrame(battery, charging, temperature, wifi, version, update == 1, jpeg)
}

internal fun displayVersion(code: Int): String =
    if (code < 1000) code.toString() else "${code / 1000}.${code % 1000}"
