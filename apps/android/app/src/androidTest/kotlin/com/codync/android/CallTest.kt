package com.codync.android

import android.Manifest
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Rule
import org.junit.Test

/** One call at a time, on whichever computer its bot is (iOS `CallTests`). */
class CallTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val mac = Computer("call-test-mac-00000001", "Mac fixture", "mac")
    private val linux = Computer("call-test-linux-000001", "Linux fixture", "linux")

    @Before fun allowTheMicrophone() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        instrumentation.uiAutomation.grantRuntimePermission(instrumentation.targetContext.packageName, Manifest.permission.RECORD_AUDIO)
    }

    @Test fun callingAnotherBotEndsTheCallUnderWay() = compose.withPreviewAccounts(mac, linux) { accounts ->
        runBlocking(Dispatchers.Main) {
            val first = requireNotNull(accounts.store(mac.id))
            val second = requireNotNull(accounts.store(linux.id))
            seed(first, Bot("ada", "Ada"))
            seed(second, Bot("bo", "Bo"))
            first.mutableState.update { it.copy(voice = VoiceCallViewState("call-1", "ada")) }
            second.mutableState.update { it.copy(actualConnection = LinkState.Ready(HostRoute.Direct)) }
            second.foreground = true
            second.startVoice("bo", accounts.stores.value)
            assertNull(first.state.value.voice)
            assertEquals("bo", second.state.value.voice?.botId)
            // Android stops an app whose service ends before it has shown its notification.
            withTimeout(20_000) { second.state.first { it.voice == null || second.voiceBinding != null } }
            second.endVoice()
            withTimeout(20_000) { VoiceService.awaitClosed() }
        }
    }
}
