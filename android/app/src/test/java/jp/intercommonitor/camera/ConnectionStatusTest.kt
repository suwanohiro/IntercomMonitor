package jp.intercommonitor.camera

import java.net.ConnectException
import java.net.SocketTimeoutException
import org.junit.Assert.assertTrue
import org.junit.Test

class ConnectionStatusTest {
    @Test fun timeoutExplainsHowToDiagnoseLinuxConnectivity() {
        val message = connectionErrorMessage(SocketTimeoutException())
        assertTrue(message.contains("応答がありません"))
        assertTrue(message.contains("TCP 50001"))
        assertTrue(message.contains("ファイアウォール"))
    }

    @Test fun refusedConnectionPointsToLinuxMonitor() {
        val message = connectionErrorMessage(ConnectException())
        assertTrue(message.contains("Linuxモニター"))
        assertTrue(message.contains("TCP 50001"))
    }
}
