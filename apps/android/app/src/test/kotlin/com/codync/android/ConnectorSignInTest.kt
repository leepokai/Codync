package com.codync.android

import android.app.Application
import androidx.test.core.app.ApplicationProvider
import com.codync.android.core.Computer
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/** Connect once more on a connector whose sign-in was left without finishing: its page opens again (#1900). */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class ConnectorSignInTest {
    private val scheduler = TestCoroutineScheduler()

    @Before fun setMain() = Dispatchers.setMain(StandardTestDispatcher(scheduler))
    @After fun resetMain() = Dispatchers.resetMain()

    /** A computer that never answers: each sign-in waits for it, then says so. */
    private fun store(): AppStore {
        val application = ApplicationProvider.getApplicationContext<Application>()
        val computer = Computer("fixture", "Studio", "fixture")
        return AppStore(application, LocalStore(application), computer, "local", 0, SupervisorJob(), {}, { _, _, _ -> })
            .apply { mutableState.update { it.copy(loading = false) } }
    }

    @Test fun connectEndsTheSignInThatStillWaitsForItsBrowser() = runTest(scheduler) {
        val store = store()
        var waiting = true
        store.action("oauth") { try { awaitCancellation() } finally { waiting = false } }
        runCurrent()
        assertFalse(store.signInConnector("github"))
        assertFalse("the one left waiting keeps every other from opening its page", waiting)
    }

    @Test fun theSignInANewerOneReplacesSaysNothing() = runTest(scheduler) {
        val store = store()
        val earlier = async { runCatching { store.signInConnector("github") } }
        runCurrent()
        val later = async { store.signInConnector("github") }
        runCurrent()
        assertTrue("it ends as its Cancel would", earlier.isCompleted && earlier.await().exceptionOrNull() is CancellationException)
        assertFalse("the newer one goes on", later.isCompleted)
        later.cancelAndJoin()
    }
}
