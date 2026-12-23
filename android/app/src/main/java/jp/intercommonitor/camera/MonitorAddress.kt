package jp.intercommonitor.camera

import java.net.Inet4Address
import java.net.InetAddress

fun parseMonitorAddress(text: String): Inet4Address? {
    val parts = text.split('.')
    if (parts.size != 4) return null
    val octets = parts.map { part ->
        if (part.isEmpty() || part.length > 3 || part.any { it !in '0'..'9' }) return null
        val value = part.toIntOrNull() ?: return null
        if (value !in 0..255) return null
        value.toByte()
    }
    val address = InetAddress.getByAddress(octets.toByteArray()) as? Inet4Address ?: return null
    if (address.isAnyLocalAddress || address.isLoopbackAddress || address.isMulticastAddress ||
        octets.all { it == 255.toByte() }) return null
    return address
}
