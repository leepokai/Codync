package com.codync.android

import android.app.Application
import androidx.test.core.app.ApplicationProvider
import com.codync.android.core.Computer
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/** Moving a bot again before the computer answered the move before. */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class RosterOrderSendTest {
    private val scheduler = TestCoroutineScheduler()

    @Before fun setMain() = Dispatchers.setMain(StandardTestDispatcher(scheduler))
    @After fun resetMain() = Dispatchers.resetMain()

    private fun store(): AppStore {
        val application = ApplicationProvider.getApplicationContext<Application>()
        return AppStore(application, LocalStore(application), Computer("fixture", "Studio", "fixture"), "local", 0, SupervisorJob(), {}, { _, _, _ -> })
            .apply { mutableState.update { it.copy(loading = false) } }
    }

    @Test fun theLastOfTheMovesMadeWhileOneIsOnItsWayGoesOutNext() = runTest(scheduler) {
        val store = store()
        val answer = CompletableDeferred<Unit>()
        val sent = mutableListOf<List<String>>()
        val refused = mutableListOf<String>()
        val move = { ids: List<String> ->
            store.reorder(ids, { refused += ids.first() }) { order -> sent += order; if (sent.size == 1) answer.await() else error("The computer said no") }
        }
        move(listOf("a", "b", "c"))
        runCurrent()
        move(listOf("b", "a", "c"))
        move(listOf("c", "b", "a"))
        runCurrent()
        assertEquals("one at a time", listOf(listOf("a", "b", "c")), sent)
        answer.complete(Unit)
        runCurrent()
        assertEquals(listOf(listOf("a", "b", "c"), listOf("c", "b", "a")), sent)
        assertEquals("only the one the computer didn't take", listOf("c"), refused)
        assertEquals(false, "reorder" in store.state.value.busy)
    }
}
