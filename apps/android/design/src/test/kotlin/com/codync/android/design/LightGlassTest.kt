package com.codync.android.design

import org.junit.Assert.assertEquals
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
}
