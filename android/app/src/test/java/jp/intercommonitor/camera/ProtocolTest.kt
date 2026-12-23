package jp.intercommonitor.camera

import java.io.ByteArrayOutputStream
import java.io.DataOutputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Test

class ProtocolTest {
    @Test fun writesNetworkOrderHeaderAndJpeg() {
        val buffer = ByteArrayOutputStream()
        writeFrame(DataOutputStream(buffer), Status(80, 1, -3, 4, 258, true), byteArrayOf(1, 2, 3))
        assertArrayEquals(byteArrayOf(80, 1, -3, 4, 1, 2, 1, 0, 0, 0, 3, 1, 2, 3), buffer.toByteArray())
    }

    @Test(expected = IllegalArgumentException::class)
    fun rejectsInvalidStatus() {
        writeFrame(DataOutputStream(ByteArrayOutputStream()), Status(101, 0, 0, 0, 1, false), byteArrayOf(1))
    }
}
