package com.codync.android

import com.codync.android.core.*
import java.io.IOException
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.coroutines.test.*
import org.junit.Assert.*
import org.junit.Test

/**
 * When a setup terminal gives up reattaching and why a start failed. Beside core's AgentSetupTest, which keeps only tests
 * the old API compiles, so the Prove check can run that one against the code before the fix.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class SetupTerminalReconnectTest {
    private class Sink : TerminalSink {
        override suspend fun write(bytes: ByteArray) {}
        override fun reset() {}
        override fun input(enabled: Boolean) {}
    }
    private open class Transport(private val runs: (Int) -> Flow<TerminalEvent>) : SetupTerminalTransport {
        var reachable = true
        var subscriptions = 0
        override suspend fun setup(cols: Int, rows: Int) = "session"
        override fun reachable() = reachable
        override fun output(term: String): Flow<TerminalEvent> = runs(++subscriptions)
        override suspend fun input(term: String, bytes: ByteArray) {}
        override suspend fun resize(term: String, cols: Int, rows: Int) {}
        override suspend fun close(term: String) {}
    }

    @Test fun reattachingGivesUpOnlyAfterThirtySecondsOfFailingWhileReachable() = runTest {
        val transport = Transport { flow { throw IOException("Drop") } }
        transport.reachable = false
        val session = SetupTerminalSession(backgroundScope, transport, clock = testScheduler.timeSource)
        session.attach(Sink()); runCurrent()
        // Unreachable (a lagging route, the app away): a minute of failures counts for nothing.
        advanceTimeBy(60_000); runCurrent()
        assertNull(session.state.value.failure)
        transport.reachable = true
        advanceTimeBy(28_000); runCurrent()
        assertNull(session.state.value.failure)
        advanceTimeBy(3_000); runCurrent()
        assertEquals(SetupTerminalFailure.Reconnect, session.state.value.failure)
        session.closeAndJoin()
    }

    @Test fun aStreamThatStayedOpenLongerThanTheBudgetDropsOnceWithoutGivingUp() = runTest {
        val transport = Transport { n ->
            flow {
                emit(TerminalEvent.Output("Open this link".toByteArray()))
                if (n == 1) { delay(120_000); throw IOException("Drop") }
                emit(TerminalEvent.Exit(0))
            }
        }
        val session = SetupTerminalSession(backgroundScope, transport, clock = testScheduler.timeSource)
        session.attach(Sink()); runCurrent()
        advanceTimeBy(125_000); runCurrent()
        assertEquals(2, transport.subscriptions)
        assertNull(session.state.value.failure)
        assertEquals(0, session.state.value.exitCode)
        session.closeAndJoin()
    }

    @Test fun oneAttemptCountsForFiveSecondsAtMost() {
        val budget = ReconnectBudget()
        repeat(5) { assertFalse(budget.failed(120.seconds, reachable = true)) }
        assertTrue(budget.failed(120.seconds, reachable = true))
        budget.reset()
        repeat(60) { assertFalse(budget.failed(1.seconds, reachable = false)) }
    }

    @Test fun aFailedStartSaysWhetherTheComputerRefusedOrIsTooOld() {
        assertEquals(SetupTerminalFailure.Start, SetupTerminalFailure.ofStart(IOException("Timed out")))
        assertEquals(SetupTerminalFailure.OutdatedHost, SetupTerminalFailure.ofStart(HostError(404, "unknown method")))
        assertEquals(SetupTerminalFailure.OutdatedHost, SetupTerminalFailure.ofStart(HostError(400, "`step` is install or login: unknown variant `node`")))
        assertEquals(SetupTerminalFailure.OutdatedHost, SetupTerminalFailure.ofStart(VersionRefused(VersionRefusal(null, null))))
        assertEquals(SetupTerminalFailure.Refused, SetupTerminalFailure.ofStart(VersionRefused(VersionRefusal("2.70.0", "2.70.0"))))
        assertEquals(SetupTerminalFailure.Refused, SetupTerminalFailure.ofStart(HostError(400, "Claude Code is not installed")))
    }
}
