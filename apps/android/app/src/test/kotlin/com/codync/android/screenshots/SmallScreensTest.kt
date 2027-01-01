package com.codync.android.screenshots

import com.codync.android.LinkPage
import org.junit.Test
import org.robolectric.RuntimeEnvironment

/** A probe, never merged: the message box's two rows over the tabs on small phones and with the largest text. */
class SmallScreensTest : Screens() {
    @Test fun `small-chat`() = screen(640, 360) { chat("relay") }
    @Test fun `small-chat-typing`() = screen(640, 360) { chat("relay"); keyboard(); type("And tag the release.") }
    @Test fun `small-thread`() = screen(640, 360) { thread() }
    @Test fun `small-thread-typing`() = screen(640, 360) { thread(); keyboard(); type("And the legend.") }
    @Test fun `small-new-thread`() = screen(640, 360) { page(LinkPage.Threads) }
    @Test fun `small-new-thread-typing`() = screen(640, 360) { page(LinkPage.Threads); keyboard(); type("Fix the pace chart") }

    @Test fun `tiny-chat`() = screen(568, 320) { chat("relay") }
    @Test fun `tiny-chat-typing`() = screen(568, 320) { chat("relay"); keyboard(); type("And tag the release.") }
    @Test fun `tiny-new-thread`() = screen(568, 320) { page(LinkPage.Threads) }
    @Test fun `tiny-new-thread-typing`() = screen(568, 320) { page(LinkPage.Threads); keyboard(); type("Fix the pace chart") }
    @Test fun `tiny-list`() = screen(568, 320) { openList() }

    @Test fun `big-chat`() = big { chat("relay") }
    @Test fun `big-chat-typing`() = big { chat("relay"); keyboard(); type("And tag the release.") }
    @Test fun `big-thread`() = big { thread() }
    @Test fun `big-new-thread`() = big { page(LinkPage.Threads) }
    @Test fun `big-new-thread-typing`() = big { page(LinkPage.Threads); keyboard(); type("Fix the pace chart") }
    @Test fun `big-list`() = big { openList() }

    private fun big(open: StoryApp.() -> Unit) {
        RuntimeEnvironment.setFontScale(2f)
        screen(740, 360, open = open)
    }

    private fun StoryApp.thread() {
        page(LinkPage.Threads)
        tap("Thread list")
        tap(CHART)
    }

    private companion object { const val CHART = "Add a weekly pace chart" }
}
