package io.github.stockyandere.mvtool

import org.junit.Assert.assertTrue
import org.junit.Test

class CodecWatchdogTest {
    @Test fun stalledCodecFailsWithItsStage() {
        var now = 0L
        val watchdog = CodecWatchdog("음악") { now }
        now = 29_999
        watchdog.check()
        now = 30_000
        val failure = runCatching { watchdog.check() }.exceptionOrNull()
        assertTrue(failure is IllegalStateException && failure.message!!.contains("음악"))
    }

    @Test fun successfulSubmissionResetsTimeoutAfterSlowRendering() {
        var now = 0L
        val watchdog = CodecWatchdog("영상") { now }
        now = 120_000 // Rendering isn't an unresponsive hardware codec.
        watchdog.activity()
        watchdog.check()
        now += 29_999
        watchdog.check()
        now++
        assertTrue(runCatching { watchdog.check() }.isFailure)
    }
}
