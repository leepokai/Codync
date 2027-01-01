package com.codync.android

import androidx.compose.ui.unit.dp
import kotlin.coroutines.EmptyCoroutineContext
import kotlinx.coroutines.CoroutineScope
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Where the page beside the drawer comes to rest, and how it follows a finger. */
class DrawerTest {
    private val drawer = Drawer(CoroutineScope(EmptyCoroutineContext), still = true).apply { fit(402f, 354f) }

    @Test fun theListLeavesAStripOfThePageToCloseItBy() {
        assertEquals(listOf(354.dp, 354.dp, 331.dp, 276.dp, 0.dp), listOf(412.dp, 1024.dp, 375.dp, 320.dp, 0.dp).map { Drawer.width(it) })
    }

    @Test fun aThrowDecidesWhereThePageRests() {
        assertFalse("let go without one, the nearer side wins", Drawer.opens(170f, 0f, 354f))
        assertTrue(Drawer.opens(180f, 0f, 354f))
        assertTrue(Drawer.opens(30f, 400f, 354f))
        assertFalse(Drawer.opens(330f, -400f, 354f))
    }

    @Test fun thePageFollowsTheFingerButBarelyPastTheDrawersEnd() {
        assertEquals(120f, Drawer.held(120f, 354f), 0f)
        assertEquals(0f, Drawer.held(-40f, 354f), 0f)
        assertEquals(372f, Drawer.held(454f, 354f), 0.01f)
    }

    @Test fun aSearchTakesTheWholeScreenAndGivesItBack() {
        drawer.open()
        assertTrue(drawer.isOpen && drawer.isShown)
        assertEquals(354f, drawer.x, 0f)
        drawer.fill(true)
        assertEquals(402f, drawer.x, 0f)
        drawer.fill(false)
        assertEquals(354f, drawer.x, 0f)
    }

    @Test fun oneListShowsAtATimeAndTheThreadsAreKeptOnceAskedFor() {
        assertFalse(drawer.listsThreads || drawer.shows(DrawerList.Bots))
        drawer.turnTo(DrawerList.Threads)
        drawer.open()
        assertTrue(drawer.shows(DrawerList.Threads) && !drawer.shows(DrawerList.Bots))
        drawer.turnTo(DrawerList.Bots)
        assertTrue("never the other list while one is on the screen", drawer.shows(DrawerList.Threads))
        drawer.close()
        drawer.turnTo(DrawerList.Bots)
        assertEquals(DrawerList.Bots to true, drawer.list to drawer.listsThreads)
    }

    @Test fun aScreenOfAnotherWidthKeepsAnOpenDrawerOpenAndAClosedOneClosed() {
        drawer.open()
        drawer.fit(320f, 276f)
        assertEquals(276f, drawer.x, 0f)
        drawer.close()
        assertFalse(drawer.isOpen || drawer.isShown)
        drawer.fit(402f, 354f)
        assertEquals(0f, drawer.x, 0f)
    }

    @Test fun aFingerTakesThePageOverWhereItStandsAndLeavesItOnTheNearerSide() {
        drawer.grab()
        drawer.drag(118f)
        assertTrue("some of the list shows while it isn't open yet", drawer.isShown && !drawer.isOpen)
        drawer.grab()
        drawer.drag(20f)
        assertEquals(138f, drawer.x, 0f)
        drawer.release(0f)
        assertFalse(drawer.isOpen || drawer.isShown)
        assertEquals(0f, drawer.x, 0f)
    }
}
