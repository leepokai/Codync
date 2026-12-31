package com.codync.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ReadingBackTest {
    private val reading = ReadingBack()
    /** How much of the conversation is under the page's end. */
    private var left = 0f

    /** The finger moves the conversation [by], up when less than nothing, in steps as a scroll has them. */
    private fun move(by: Int) = repeat(10) {
        left -= by / 10f
        reading.move(by / 10f, left)
    }

    @Test fun theTabsGoOnTheWayBackAndComeOnTheWayDown() {
        move(-85)
        assertFalse("close to the newest message", reading.isOn)
        move(-20)
        assertTrue(reading.isOn)
        move(20)
        assertTrue("a finger that wavers", reading.isOn)
        move(-400)
        move(30)
        assertFalse(reading.isOn)
        move(-20)
        assertFalse("wavering the other way", reading.isOn)
        move(-10)
        assertTrue(reading.isOn)
    }

    @Test fun onceTheTabsAreBackItTakesTheWholeWayAgain() {
        move(-300)
        reading.stop()
        assertFalse(reading.isOn)
        move(-20)
        assertFalse(reading.isOn)
        move(-10)
        assertTrue(reading.isOn)
    }
}
