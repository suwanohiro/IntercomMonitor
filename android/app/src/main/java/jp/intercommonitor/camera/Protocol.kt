package jp.intercommonitor.camera

import java.io.DataOutputStream

data class Status(val battery: Int, val charging: Int, val temperature: Int, val wifi: Int, val version: Int, val update: Boolean)

fun writeFrame(out: DataOutputStream, status: Status, jpeg: ByteArray) {
    require(status.battery in 0..100 && status.charging in 0..2 && status.temperature in -128..127)
    require(status.wifi in 0..4 && status.version in 0..65535 && jpeg.isNotEmpty())
    out.writeByte(status.battery)
    out.writeByte(status.charging)
    out.writeByte(status.temperature)
    out.writeByte(status.wifi)
    out.writeShort(status.version)
    out.writeByte(if (status.update) 1 else 0)
    out.writeInt(jpeg.size)
    out.write(jpeg)
}
