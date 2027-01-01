package com.codync.android

import androidx.compose.animation.core.animate
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import com.codync.android.design.Motion
import com.codync.android.design.reduceMotion
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * The list under the page at its left, and where the page stands: at rest, under a finger or on its way (iOS `Drawer`;
 * docs/design/ui-conventions/phone-navigation.md#the-drawer). In a wide window they stand side by side. Its lengths are pixels.
 * [still]: with less motion asked for the page changes places at once, while a finger still takes it along.
 */
@Stable internal class Drawer(private val scope: CoroutineScope, private val still: Boolean) {
    /** How far the page stands aside. */
    var x by mutableFloatStateOf(0f)
        private set
    /** Open, or on its way there. */
    var isOpen by mutableStateOf(false)
        private set
    /** Some of it is on the screen. */
    var isShown by mutableStateOf(false)
        private set
    /** The window has room for a list and the page: they stand side by side, and nothing opens or closes. */
    var stands by mutableStateOf(false)
        private set
    /** A link just led to another page beside the list that stands: what the list had open over the app goes, and nothing else. */
    var isLeft by mutableStateOf(false)
    /** The list takes the whole screen, nothing of the page beside it: while something is searched for in it. */
    var fillsScreen by mutableStateOf(false)
        private set
    /** What it lists. */
    var list by mutableStateOf(DrawerList.Bots)
        private set
    /** The threads have been asked for once: their list is kept from then on. */
    var listsThreads by mutableStateOf(false)
        private set
    private var screen = 1f
    private var room = 1f
    private var grabbed = 0f
    private var openedBy = DrawerOpening.Button
    private var motion: Job? = null
    private val width get() = if (fillsScreen) screen else room

    /** How much of the list is out, from 0 to 1. */
    val progress: Float get() = if (stands) 1f else minOf(1f, x / room)

    /** On a [screen] this wide, of which the list takes [room]; whether it [stands] there for good. */
    fun fit(screen: Float, room: Float, stands: Boolean = false) {
        this.screen = screen
        this.room = room
        if (stands && !this.stands) Analytics.capture(AnalyticsEvent.SidebarShown)
        this.stands = stands
        if (stands) {
            motion?.cancel()
            isOpen = false
            isShown = false
            x = 0f
        } else if (isOpen) rest(true)
    }

    /** Puts [list] in it; never while some of the other is on the screen. */
    fun turnTo(list: DrawerList) {
        if (isShown) return
        this.list = list
        if (list == DrawerList.Threads) listsThreads = true
    }

    /** Whether [list] is on the screen, or some of it. */
    fun shows(list: DrawerList): Boolean = (isShown || stands) && this.list == list

    fun fill(whole: Boolean) {
        if (whole == fillsScreen) return
        fillsScreen = whole
        if (isOpen) rest(true)
    }

    fun open() {
        if (stands) return
        openedBy = DrawerOpening.Button
        rest(true)
    }

    /** [ended]: what closed it, for `drawer_used`; [velocity]: that of the finger that let the page go. */
    fun close(ended: DrawerEnd = DrawerEnd.Closed, velocity: Float = 0f) {
        if (stands && ended == DrawerEnd.Left) isLeft = true
        if (!isOpen) return
        Analytics.capture(AnalyticsEvent.DrawerUsed(list, openedBy, ended))
        rest(false, velocity)
    }

    /** A finger comes down on the page, wherever it is. */
    fun grab() { grabbed = x }

    /** Holds the page [distance] from where it was grabbed, whatever had it on its way. */
    fun drag(distance: Float) {
        motion?.cancel()
        isShown = true
        x = held(grabbed + distance, width)
    }

    fun release(velocity: Float) {
        val opens = opens(x, velocity, width)
        if (opens && !isOpen) openedBy = DrawerOpening.Swipe
        if (isOpen && !opens) close(velocity = velocity) else rest(opens, velocity)
    }

    private fun rest(open: Boolean, velocity: Float = 0f) {
        motion?.cancel()
        isOpen = open
        if (open) isShown = true
        val end = if (open) width else 0f
        if (still) {
            x = end
            isShown = open
        } else motion = scope.launch {
            // Thrown at the screen's edge, the spring would carry the page past it.
            animate(x, end, velocity, Motion.drawer) { at, _ -> x = at.coerceAtLeast(0f) }
            isShown = open
        }
    }

    companion object {
        /** What the list's bar needs. */
        val WIDTH = 354.dp

        /** Narrower than this, as on a phone 320 wide, the bar has room for its title only without the account button's arrow. */
        val TIGHT = 300.dp

        /** On a narrow [screen] less: the 44 left beside it close the drawer. */
        fun width(screen: Dp): Dp = (screen - 44.dp).coerceIn(0.dp, WIDTH)

        /** Whether a page as wide as a phone's is left beside the list. Not on a phone on its side, which is how it lies under the screen viewer. */
        fun stands(window: DpSize): Boolean = window.width - width(window.width) >= 390.dp && window.height >= 480.dp

        /** Whether a page let go at [x] comes to rest open: where the throw would take it decides, so a gentle flick counts. */
        fun opens(x: Float, velocity: Float, width: Float): Boolean = x + velocity * 0.42f > width / 2

        /** Where a finger at [x] holds the page: past the drawer's end it follows only a little. */
        fun held(x: Float, width: Float): Float = maxOf(0f, if (x > width) width + (x - width) * 0.18f else x)
    }
}

@Composable internal fun rememberDrawer(): Drawer {
    val scope = rememberCoroutineScope()
    val still = reduceMotion()
    return remember { Drawer(scope, still) }
}
