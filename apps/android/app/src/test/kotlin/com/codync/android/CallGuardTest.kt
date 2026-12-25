package com.codync.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The one button of a message box, as it turns into Call under a finger, on a clock the test moves (iOS `CallGuardTests`). */
class CallGuardTest {
    private var now = 0L
    private val ignored = mutableListOf<AnalyticsEvent>()

    private fun box(vararg shown: ComposerButton) = CallGuard({ now }, ignored::add).also { shown.forEach(it::shows) }

    /** One tap: whether it started a call. */
    private fun CallGuard.press(): Boolean {
        pressBegan()
        return startsCall().also { pressEnded() }
    }

    @Test fun aPressJustAfterStopBecameCallStartsNoCall() {
        val box = box(ComposerButton.Stop, ComposerButton.Call)
        now += CallGuard.QUIET_MS - 1
        assertFalse(box.press())
        now += CallGuard.QUIET_MS
        assertTrue(box.press())
        assertEquals(listOf(AnalyticsEvent.CallPressIgnored(CallReplaced.Stop)), ignored)
    }

    @Test fun aPressThatBeganOnStopNeverStartsACallHoweverLongItIsHeld() {
        val box = box(ComposerButton.Stop)
        box.pressBegan()
        box.shows(ComposerButton.Call)
        now += 60_000
        assertFalse(box.startsCall())
    }

    @Test fun tapsInARowOnStopStartNoCallWhenTheReplyEndsBetweenThem() {
        val box = box(ComposerButton.Stop, ComposerButton.Call)
        repeat(5) {
            now += CallGuard.QUIET_MS * 6 / 10
            assertFalse("tap ${it + 1}", box.press())
        }
    }

    @Test fun aBoxThatOpensWithCallOrHasShownItAWhileCallsAtOnce() {
        assertTrue(box(ComposerButton.Call).press())
        val box = box(ComposerButton.Stop, ComposerButton.Call)
        now += CallGuard.QUIET_MS
        // The box draws again with the same button.
        box.shows(ComposerButton.Call)
        assertTrue(box.press())
    }

    @Test fun theSecondTapOnWhatCallReplacedStartsNoCall() {
        assertFalse(box(ComposerButton.Send, ComposerButton.Call).press())
        assertFalse(box(ComposerButton.Interrupt, ComposerButton.Call).press())
        assertEquals(listOf(CallReplaced.Send, CallReplaced.Interrupt).map(AnalyticsEvent::CallPressIgnored), ignored)
    }

    /** TalkBack acts on the button with no press before. */
    @Test fun aPressWithoutABeginningCountsFromWhenItActs() {
        val box = box(ComposerButton.Stop, ComposerButton.Call)
        assertFalse(box.startsCall())
        now += CallGuard.QUIET_MS
        assertTrue(box.startsCall())
    }

    @Test fun aPressOnStopLetGoElsewhereLeavesNothingBehind() {
        val box = box(ComposerButton.Stop)
        box.pressBegan()
        box.pressEnded()
        box.shows(ComposerButton.Call)
        now += CallGuard.QUIET_MS
        assertTrue(box.startsCall())
    }
}
