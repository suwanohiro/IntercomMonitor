package jp.intercommonitor.camera

import java.net.Inet4Address

internal const val DEFAULT_DISCOVERY_PORT = 50000
internal const val DEFAULT_STREAM_PORT = 50001

internal fun parsePort(text: String): Int? =
    text.toIntOrNull()?.takeIf { it in 1..65535 }

internal fun parseMonitorAddresses(text: String): List<Inet4Address>? {
    if (text.isBlank()) return emptyList()
    val addresses = text.split(',').map { parseMonitorAddress(it.trim()) ?: return null }
    return addresses.distinct()
}
