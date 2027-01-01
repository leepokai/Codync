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
    @Test fun `big-thread-typing`() = big { thread(); keyboard(); type("And the legend.") }

    // A phone as tall as most, with the largest text.
    @Test fun `tall-big-chat`() = tall { chat("relay") }
    @Test fun `tall-big-chat-typing`() = tall { chat("relay"); keyboard(); type("And tag the release.") }
    @Test fun `tall-big-thread`() = tall { thread() }
    @Test fun `tall-big-new-thread`() = tall { page(LinkPage.Threads) }
    @Test fun `tall-big-new-thread-typing`() = tall { page(LinkPage.Threads); keyboard(); type("Fix the pace chart") }
    @Test fun `tall-big-list`() = tall { openList() }

    // A message of eight lines over the keyboard.
    @Test fun `small-new-thread-lines`() = screen(640, 360) { page(LinkPage.Threads); keyboard(); type(LINES) }
    @Test fun `tall-new-thread-lines`() = screen { page(LinkPage.Threads); keyboard(); type(LINES) }
    @Test fun `small-chat-lines`() = screen(640, 360) { chat("relay"); keyboard(); type(LINES) }
    @Test fun `small-thread-lines`() = screen(640, 360) { thread(); keyboard(); type(LINES) }
    @Test fun `tiny-chat-lines`() = screen(568, 320) { chat("relay"); keyboard(); type(LINES) }
    @Test fun `tiny-new-thread-lines`() = screen(568, 320) { page(LinkPage.Threads); keyboard(); type(LINES) }
    @Test fun `tiny-thread-lines`() = screen(568, 320) { thread(); keyboard(); type(LINES) }
    @Test fun `big-thread-lines`() = big { thread(); keyboard(); type(LINES) }
    @Test fun `small-artifact-lines`() = screen(640, 360) { chat("atlas"); open("Weekly pace report"); tap(ABOUT); keyboard(); type(LINES) }
    @Test fun `tiny-artifact-lines`() = screen(568, 320) { chat("atlas"); open("Weekly pace report"); tap(ABOUT); keyboard(); type(LINES) }
    @Test fun `tall-chat-lines`() = screen { chat("relay"); keyboard(); type(LINES) }
    @Test fun `tall-thread-lines`() = screen { thread(); keyboard(); type(LINES) }
    @Test fun `big-chat-lines`() = big { chat("relay"); keyboard(); type(LINES) }
    @Test fun `big-new-thread-lines`() = big { page(LinkPage.Threads); keyboard(); type(LINES) }
    @Test fun `tall-big-new-thread-lines`() = tall { page(LinkPage.Threads); keyboard(); type(LINES) }
    @Test fun `tall-new-thread-line`() = screen { page(LinkPage.Threads); keyboard(); type("Fix the pace chart") }

    // Frame by frame: the keyboard up and down again, and the page opened from the list with its keyboard.
    @Test fun `film-keyboard`() = film { page(LinkPage.Threads); film("film-up", 312); film("film-down", 0) }
    @Test fun `film-open`() = film { page(LinkPage.Threads); tap("Thread list"); film("film-open", 312, from = 6) { press("New thread") } }

    private fun film(open: StoryApp.() -> Unit) {
        moves = true
        try { screen(640, 360, open = open) } finally { moves = false }
    }

    private fun tall(open: StoryApp.() -> Unit) {
        RuntimeEnvironment.setFontScale(2f)
        screen(open = open)
    }

    private fun big(open: StoryApp.() -> Unit) {
        RuntimeEnvironment.setFontScale(2f)
        screen(740, 360, open = open)
    }

    private fun StoryApp.thread() {
        page(LinkPage.Threads)
        tap("Thread list")
        tap(CHART)
    }

    /** Opens what a message further up holds. */
    private fun StoryApp.open(label: String) {
        reach(label)
        tap(label)
    }

    private companion object {
        const val CHART = "Add a weekly pace chart"
        const val ABOUT = "Message about “Weekly pace report”"
        val LINES = (1..8).joinToString("\n") { "Line $it of what it should work on" }
    }
}
