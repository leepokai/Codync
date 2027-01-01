package com.codync.android

import android.app.Application
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpRect
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/**
 * What a message box and the lists over it do with the room over a small phone's keyboard (docs/guides/composer.md#on-a-small-phone),
 * on plain boxes of about the sizes the real ones have: lines of text over [BUTTONS], a list that wants [LIST] and can do with two of its
 * rows, and waiting messages that want [WAITING] and can do with one. `SmallPhoneBoxTest` has the real ones.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class BoxRoomTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()
    /** What the page has below its header. */
    private var room by mutableStateOf(0.dp)
    /** How often a box was told of as cut: what `message_box_cut` counts. */
    private var cuts = 0

    @Test fun `with room enough everything is as tall as it wants to be`() {
        show(under = 360.dp, words = LINE, list = true)
        assertEquals(listOf(LIST, LINE, BUTTONS), heights("list", "words", "buttons"))
        assertEquals("the rest of the page is the chat's", 360.dp - LIST - GAP - LINE - BUTTONS, top("list"))
    }

    @Test fun `a long message stops under the header`() {
        show(SMALL_PHONE, words = LINE * 8)
        assertEquals(listOf(SMALL_PHONE - BUTTONS, BUTTONS), heights("words", "buttons"))
        assertEquals(0.dp, top("words"))
    }

    @Test fun `the words give way before the list does`() {
        show(SMALL_PHONE, words = LINE * 8, list = true)
        assertEquals(listOf(SMALL_PHONE - GAP - LINE - BUTTONS, LINE, BUTTONS), heights("list", "words", "buttons"))
        assertEquals(0.dp, top("list"))
    }

    @Test fun `waiting messages give way before the list in use`() {
        show(under = 290.dp, words = LINE, waiting = true, list = true)
        assertEquals(listOf(ONE_ROW, 290.dp - ONE_ROW - GAP * 2 - LINE - BUTTONS, LINE, BUTTONS), heights("waiting", "list", "words", "buttons"))
    }

    @Test fun `waiting messages with no room for a row under the header leave it to the list in use`() {
        show(SMALL_PHONE, words = LINE * 8, waiting = true, list = true)
        assertEquals(listOf(0.dp, SMALL_PHONE - GAP * 2 - LINE - BUTTONS, LINE, BUTTONS), heights("waiting", "list", "words", "buttons"))
        assertEquals(0.dp, top("waiting"))
    }

    @Test fun `waiting messages alone keep a row, over the header if they must`() {
        show(under = 130.dp, words = LINE * 8, waiting = true)
        assertEquals(listOf(ONE_ROW, LINE, BUTTONS), heights("waiting", "words", "buttons"))
        assertEquals(130.dp - ONE_ROW - GAP - LINE - BUTTONS, top("waiting"))
    }

    @Test fun `only what can give no more goes on over the header`() {
        show(under = 130.dp, words = LINE * 8, waiting = true, list = true)
        assertEquals(listOf(0.dp, TWO_ROWS, LINE, BUTTONS), heights("waiting", "list", "words", "buttons"))
        assertEquals(130.dp - TWO_ROWS - GAP - LINE - BUTTONS, top("list"))
    }

    @Test fun `a screen too small for both keeps the box whole`() {
        show(under = 40.dp, words = LINE, list = true)
        assertEquals(listOf(HEADER + 40.dp - GAP - LINE - BUTTONS, LINE, BUTTONS), heights("list", "words", "buttons"))
        assertEquals("from the top of the screen", -HEADER, top("list"))
    }

    @Test fun `a box that is whole over the header is not told of as cut`() {
        show(under = 130.dp, words = LINE * 8, waiting = true, list = true)
        letPass(1_100)
        assertEquals(0, cuts)
    }

    @Test fun `a screen shorter than the box itself is told of once it has been so for a second`() {
        show(SHORTER_THAN_THE_BOX, words = LINE)
        letPass(500)
        compose.runOnIdle { room = SMALL_PHONE }
        letPass(1_100)
        assertEquals("only for a moment", 0, cuts)
        compose.runOnIdle { room = SHORTER_THAN_THE_BOX }
        letPass(1_100)
        assertEquals(1, cuts)
    }

    /** A page with room for [under] below its header, and at its end a box of [words] with what shows over it. */
    private fun show(under: Dp, words: Dp, waiting: Boolean = false, list: Boolean = false) {
        room = under
        compose.setContent {
            Box(Modifier.testTag("page").requiredSize(300.dp, HEADER + room)) {
                Box(Modifier.align(Alignment.BottomCenter).staysUnder(HEADER)) {
                    BoxUnderLists {
                        if (waiting) Rows("waiting", WAITING, least = 1)
                        if (list) Rows("list", LIST, least = 2)
                        // The chat's other list, which isn't open: it must not pass for the one in use.
                        AnimatedVisibility(visible = false) { Rows("closed", LIST, least = 2) }
                        Column(Modifier.tellsWhenCut { cuts++ }) {
                            Box(Modifier.testTag("words").fillMaxWidth().weight(1f, fill = false).canDoWith(LINE).height(words))
                            Box(Modifier.testTag("buttons").fillMaxWidth().height(BUTTONS))
                        }
                    }
                }
            }
        }
    }

    /** Five rows that take [height] together and scroll. */
    @Composable private fun Rows(tag: String, height: Dp, least: Int) = RowsToScroll(least, Modifier.testTag(tag).verticalScroll(rememberScrollState())) {
        repeat(5) { Box(Modifier.fillMaxWidth().height(height / 5)) }
    }

    /** Lets [ms] go by once what changed is laid out. */
    private fun letPass(ms: Long) {
        compose.waitForIdle()
        compose.mainClock.advanceTimeBy(ms)
        compose.waitForIdle()
    }

    private fun bounds(part: String): DpRect = compose.onNodeWithTag(part).getUnclippedBoundsInRoot()

    private fun heights(vararg parts: String): List<Dp> = parts.map { bounds(it).height }

    /** How far [part] begins under the header. */
    private fun top(part: String): Dp = bounds(part).top - bounds("page").top - HEADER

    private companion object {
        val HEADER = 102.dp
        /** What a 312 dp keyboard leaves under the header of a phone 640 dp high. */
        val SMALL_PHONE = 226.dp
        val LINE = 20.dp
        val BUTTONS = 86.dp
        /** With the header's place too, some dp less than [LINE] and [BUTTONS] take. */
        val SHORTER_THAN_THE_BOX = (-10).dp
        val LIST = 230.dp
        val TWO_ROWS = LIST / 5 * 2
        val WAITING = 190.dp
        val ONE_ROW = WAITING / 5
        val GAP = 6.dp
    }
}
