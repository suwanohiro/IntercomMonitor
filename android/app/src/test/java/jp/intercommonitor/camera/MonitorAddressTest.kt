package jp.intercommonitor.camera

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class MonitorAddressTest {
    @Test fun acceptsNumericUnicastAddresses() {
        assertEquals("192.168.11.20", parseMonitorAddress("192.168.11.20")?.hostAddress)
        assertEquals("10.0.2.2", parseMonitorAddress("10.0.2.2")?.hostAddress)
    }

    @Test fun rejectsInvalidOrNonRemoteAddresses() {
        for (address in listOf("", "monitor.local", "192.168.1", "256.1.1.1",
            "1.2.3.-1", "0.0.0.0", "127.0.0.1", "224.0.0.1", "255.255.255.255")) {
            assertNull(address, parseMonitorAddress(address))
        }
    }
}
