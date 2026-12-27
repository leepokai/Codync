package com.codync.android.design

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LightGlassTest {
    private val ms = 1_000_000L

    /** Whether any of [count] frames of [nanos] settles that drawing is slow. */
    private fun SlowDrawing.told(count: Int, nanos: (Int) -> Long) = (0 until count).count { add(nanos(it)) }

    @Test fun framesAPhoneCannotDrawInTimeTurnGlassLightOnce() {
        assertEquals(1, SlowDrawing().told(1_000) { 40 * ms })
        // A very slow phone draws few frames: it needn't draw hundreds first.
        assertEquals(1, SlowDrawing().told(SlowDrawing.FRAMES) { 250 * ms })
    }

    @Test fun aPhoneThatKeepsUpKeepsItsGlass() {
        assertEquals(0, SlowDrawing().told(5_000) { 12 * ms })
        // A GPU slowed down to save power, and a hitch now and then.
        assertEquals(0, SlowDrawing().told(5_000) { if (it % 10 == 0) 80 * ms else 20 * ms })
    }

    @Test fun aSlowFirstScreenAloneDoesNotDecideIt() {
        val drawing = SlowDrawing()
        assertEquals(0, drawing.told(20) { 100 * ms })
        assertEquals(0, drawing.told(2_000) { 8 * ms })
    }

    @Test fun whatMovesStepsThirtyTimesASecondWhateverTheScreen() {
        for (rate in listOf(60, 90, 120)) {
            val frame = 1_000_000_000L / rate
            var steps = 0
            var now = 0L
            while (now < 10_000_000_000L) {
                steps++
                // The next frame of the screen after the wait.
                now = ((now + AnimationTick.wait(now) * ms) / frame + 1) * frame
            }
            assertTrue("$steps steps in 10 s at $rate Hz", steps in 290..301)
        }
    }

    @Test fun everythingThatMovesStepsInTheSameFrame() {
        val frame = 1_000_000_000L / 60
        fun next(now: Long) = ((now + AnimationTick.wait(now) * ms) / frame + 1) * frame
        // Two that started a frame apart meet at the next step and stay together.
        var first = next(100 * frame)
        var second = next(101 * frame)
        repeat(3) { if (first < second) first = next(first) else if (second < first) second = next(second) }
        repeat(100) { assertEquals(first, second); first = next(first); second = next(second) }
        assertFalse(AnimationTick.wait(first) <= 0)
    }
}
