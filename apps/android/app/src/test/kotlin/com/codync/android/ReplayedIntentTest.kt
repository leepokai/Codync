package com.codync.android

import android.app.Application
import android.content.Intent
import android.net.Uri
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/** What opens again as Android hands the activity its first intent back (after a restore, or from Recents), and what was once ([happenedOnce]). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class ReplayedIntentTest {
    private val chat = "codync-dev://bot/scout?scope=local&computer=AAAAAAAAAAAAAAAAAAAAAA"
    private fun link(uri: String) = Intent(Intent.ACTION_VIEW, Uri.parse(uri))

    @Test fun `a call, a share and a bot's chat were asked for once`() {
        assertTrue(Intent(LiveShortcut.ACTION).happenedOnce())
        assertTrue(Intent(Intent.ACTION_SEND).setType("text/plain").happenedOnce())
        assertTrue("the app opens with the chat it was left with", link(chat).happenedOnce())
        assertTrue("a widget's or an older alert's empty name is no thread", link("$chat&thread=").happenedOnce())
    }

    @Test fun `a workflow, a thread and the usage open again, and so does the app itself`() {
        assertFalse(link("$chat&workflow=w1").happenedOnce())
        assertFalse(link("$chat&thread=t1").happenedOnce())
        assertFalse(link(chat).putExtra(NotificationDisplay.WORKFLOW_ID, "w1").happenedOnce())
        assertFalse(link(chat).putExtra(NotificationDisplay.THREAD_ID, "t1").happenedOnce())
        assertFalse(link("codync-dev://usage?scope=local&computer=AAAAAAAAAAAAAAAAAAAAAA").happenedOnce())
        assertFalse(Intent(Intent.ACTION_MAIN).happenedOnce())
    }
}
