package com.codync.android

import android.app.Application
import android.content.Context
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/** Every tab stays alive, so the bot list has already drawn its pinned workflows when the Workflows page changes them. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class WorkflowPinsTest {
    private val context = ApplicationProvider.getApplicationContext<Application>()

    @Test fun aListThatDrewThePinsFollowsAChangeMadeOnAnotherPage() {
        val drawn by derivedStateOf { WorkflowPins.load(context, "mac") }
        assertEquals(emptyList<String>(), drawn)
        WorkflowPins.toggle(context, "mac", "release")
        assertEquals(listOf("release"), drawn)
        WorkflowPins.toggle(context, "mac", "triage")
        assertEquals(listOf("triage", "release"), drawn)
        WorkflowPins.forget(context, "mac", "release")
        assertEquals(listOf("triage"), drawn)
    }

    @Test fun aPinNoLongerStoredIsGone() {
        WorkflowPins.toggle(context, "mac", "release")
        context.getSharedPreferences("codync-workflows", Context.MODE_PRIVATE).edit().clear().commit()
        assertEquals(emptyList<String>(), WorkflowPins.load(context, "mac"))
    }

    @Test fun aComputersPinsAreItsOwn() {
        WorkflowPins.toggle(context, "studio", "release")
        assertEquals(emptyList<String>(), WorkflowPins.load(context, "laptop"))
    }
}
