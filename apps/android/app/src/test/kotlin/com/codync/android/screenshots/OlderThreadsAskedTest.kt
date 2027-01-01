package com.codync.android.screenshots

import com.codync.android.LinkPage
import org.junit.Assert.assertEquals
import org.junit.Test

/** A probe, never merged: when the app, opened on its Bots tab, asks its computers for their older threads. */
class OlderThreadsAskedTest : Screens() {
    @Test fun `older-threads-asked`() = screen {
        println("PROBE on Bots: ${askedOlder()}")
        val onBots = askedOlder()
        page(LinkPage.Threads)
        println("PROBE on Threads: ${askedOlder()}")
        assertEquals("asked on the Threads tab", computers.map { it.name }, askedOlder())
        assertEquals("asked while the app shows its Bots tab", emptyList<String>(), onBots)
    }

    private fun StoryApp.askedOlder() = computers.filter { computer -> computer.asked.any { it.method == "olderThreads" } }.map { it.name }
}
