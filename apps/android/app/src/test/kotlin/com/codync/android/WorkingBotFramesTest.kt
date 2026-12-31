package com.codync.android

import android.app.Application
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.test.core.app.ApplicationProvider
import com.codync.android.design.CharacterAvatar
import com.codync.android.design.CodyncTheme
import com.codync.android.design.ThinkingOrb
import com.codync.android.design.lastOf
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode
import org.robolectric.annotation.GraphicsMode

/** What a page that shows a working bot costs: each of its frames blurs what lies behind the glass again (#347). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@ConscryptMode(ConscryptMode.Mode.OFF)
class WorkingBotFramesTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()

    @Test fun aWorkingBotDrawsItsPageThirtyTimesASecondAtMost() {
        compose.mainClock.autoAdvance = false
        compose.setContent {
            CodyncTheme(dark = false) {
                CharacterAvatar("blob", "blue", status = "working")
                ThinkingOrb()
            }
        }
        repeat(30) { compose.mainClock.advanceTimeByFrame() }
        // A frame is drawn when something shown changed in it.
        var changed = false
        val observer = Snapshot.registerApplyObserver { states, _ -> if (states.isNotEmpty()) changed = true }
        var drawn = 0
        try {
            // 120 frames of a 60 Hz screen: 2 s.
            repeat(120) {
                changed = false
                compose.mainClock.advanceTimeByFrame()
                compose.runOnIdle { Snapshot.sendApplyNotifications() }
                if (changed) drawn++
            }
        } finally { observer.dispose() }
        assertTrue("$drawn frames drawn in 2 s", drawn in 40..64)
    }

    /** A thread's page puts its bot and that one's computer together each time: that alone must not ask for the next time. */
    @Test fun aPageThatKeepsWhatItShowsIsComposedOnceForAReply() {
        compose.mainClock.autoAdvance = false
        var reply by mutableStateOf("On it")
        val composed = mutableListOf<String>()
        compose.setContent {
            composed += reply
            lastOf(Any())
        }
        repeat(2) { compose.mainClock.advanceTimeByFrame() }
        compose.runOnIdle {
            composed.clear()
            reply = "Done"
            Snapshot.sendApplyNotifications()
        }
        repeat(10) { compose.mainClock.advanceTimeByFrame() }
        compose.runOnIdle { assertEquals(listOf("Done"), composed) }
    }
}
