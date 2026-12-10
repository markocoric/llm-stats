package com.llmstats.android.notify

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The first reading after an install is a baseline, not a warning transition.
 *
 * This is the fix for a real device observation: an account already below its
 * threshold produced a heads-up the moment the app was installed, covering the top
 * of the status screen. AlertLog must remember that it had never seen the account.
 */
class AlertLogTest {

    private fun dir(): File = File.createTempFile("alertlog", "").apply { delete(); mkdirs() }

    @Test
    fun unseenAccountHasNoPreviousWarningState() {
        val log = AlertLog(File(dir(), "alert-log.txt"))
        assertNull(log.previousWarning("account-a"))
    }

    @Test
    fun firstObservationIsRecordedWithoutImplyingATransition() {
        val log = AlertLog(File(dir(), "alert-log.txt"))

        // evaluate() records the baseline and returns without alerting.
        assertNull(log.previousWarning("account-a"))
        log.recordState("account-a", true)

        assertTrue(log.previousWarning("account-a")!!)
        assertFalse("no alert should have been marked yet", log.alertedOn("account-a", "2026-12-10"))
    }

    @Test
    fun stateTransitionsSurviveAProcessRestart() {
        val file = File(dir(), "alert-log.txt")
        AlertLog(file).apply {
            recordState("a", true)
            markAlerted("a", "2026-12-10")
        }

        val reopened = AlertLog(file) // simulates a fresh process / reboot
        assertTrue(reopened.previousWarning("a")!!)
        assertTrue(reopened.alertedOn("a", "2026-12-10"))
    }

    @Test
    fun recoveryClearsTheDailyAlertButKeepsTheTransitionState() {
        val log = AlertLog(File(dir(), "alert-log.txt"))
        log.recordState("a", true)
        log.markAlerted("a", "2026-12-10")

        log.clear("a")
        log.recordState("a", false)

        assertFalse(log.alertedOn("a", "2026-12-10"))
        assertEquals(false, log.previousWarning("a"))
    }

    @Test
    fun aRepeatedWarningDoesNotReopenTheSameDay() {
        val log = AlertLog(File(dir(), "alert-log.txt"))
        log.recordState("a", false)
        log.markAlerted("a", "2026-12-10")
        log.recordState("a", true)

        assertTrue(log.alertedOn("a", "2026-12-10"))
        assertFalse(log.alertedOn("a", "2026-12-11"))
    }
}
