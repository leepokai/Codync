package com.codync.android.design

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AnimationTickTest {
    /** The first frame of a screen that draws one every [frame] after the wait that follows the step at [now]. */
    private fun next(now: Long, frame: Long) = ((now + AnimationTick.wait(now) * 1_000_000L) / frame + 1) * frame

    @Test fun whatMovesStepsThirtyTimesASecondWhateverTheScreen() {
        for (rate in listOf(60, 90, 120)) {
            val frame = 1_000_000_000L / rate
            val steps = generateSequence(0L) { next(it, frame) }.takeWhile { it < 10_000_000_000L }.count()
            assertTrue("$steps steps in 10 s at $rate Hz", steps in 290..301)
        }
    }

    @Test fun everythingThatMovesStepsInTheSameFrame() {
        val frame = 1_000_000_000L / 60
        // Two that started a frame apart meet at the next step and stay together.
        var first = next(100 * frame, frame)
        var second = next(101 * frame, frame)
        repeat(3) { if (first < second) first = next(first, frame) else if (second < first) second = next(second, frame) }
        repeat(100) { assertEquals(first, second); first = next(first, frame); second = next(second, frame) }
    }
}
