package com.codync.android.core

import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.coroutines.test.*
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

/** The computer's installs as the apps read them; the desktop's `shared/agent-setups.test.ts` checks the same. */
@OptIn(ExperimentalCoroutinesApi::class)
class AgentSetupsTest {
    private fun item(term: String, state: AgentSetup.State, backend: String = "dsh", step: String = "install") = AgentSetup(backend, step, term,
        "npm install -g x", state, when (state) { AgentSetup.State.Failed -> 1; AgentSetup.State.Done -> 0; else -> null })

    private fun json(text: String) = WireJson.parseToJsonElement(text)

    /** #596: the Agent pickers never call an installed agent "not installed". */
    @Test fun `an agent that can't run says why in the pickers`() {
        val pi = AgentBackend("pi", "Pi", installed = true, curated = true, node = "missing")
        assertEquals("Pi (needs Node.js)", pi.pickerName)
        assertEquals("Pi", pi.copy(available = true).pickerName)
        assertEquals("Pi (can't run yet)", pi.copy(node = null).pickerName)
        assertEquals("Pi (not installed)", pi.copy(installed = false).pickerName)
        assertEquals("Pi (needs Node.js)", pi.copy(installed = false, curated = false).pickerName)
        assertEquals("Pi (not installed)", pi.copy(installed = false, curated = false, node = null).pickerName)
    }

    @Test fun `setups from the host are read, and what this app can not read is left out`() {
        val setups = AgentSetup.list(json("""[
            {"backend": "dsh", "step": "install", "term": "a", "command": "npm install -g @deepseek-ai/dsh", "state": "running", "code": null, "elapsed": 3},
            {"backend": "x", "step": "login", "term": "b", "state": "running"},
            {"backend": "x", "step": "install", "term": "c", "state": "later"},
            {"backend": "", "step": "node", "term": "d", "state": "failed", "code": 2},
            {"step": "install", "term": "e", "state": "done"},
            null, 3, "text"]"""))
        assertEquals(listOf("a", "d"), setups.map { it.term })
        assertEquals("npm install -g @deepseek-ai/dsh", setups[0].command)
        assertNull(setups[0].code)
        assertEquals(2, setups[1].code)
        assertEquals("", AgentSetup.list(json("""[{"backend": "dsh", "step": "install", "term": "f", "state": "done"}]"""))[0].command)
        assertEquals(emptyList<AgentSetup>(), AgentSetup.list(null))
        assertEquals(emptyList<AgentSetup>(), AgentSetup.list(json("""{"not": "a list"}""")))
    }

    @Test fun `hello carries the installs and their event never rewinds the stream`() {
        val hello = MirrorEvent.decode(json("""{"type": "hello", "hostId": "h", "rev": 4,
            "agentSetups": [{"backend": "dsh", "step": "install", "term": "a", "state": "needsInput"}, {"backend": "dsh", "step": "install", "term": "b", "state": "?"}]}""").jsonObject)
        assertEquals(listOf("a"), (hello as MirrorEvent.Hello).agentSetups?.map { it.term })
        val older = MirrorEvent.decode(json("""{"type": "hello", "hostId": "h", "rev": 4}""").jsonObject)
        // A host before background installs: the apps keep watching an install to its end there.
        assertNull((older as MirrorEvent.Hello).agentSetups)
        val event = MirrorEvent.decode(json("""{"type": "agentSetups", "setups": [{"backend": "dsh", "step": "install", "term": "a", "state": "done", "code": 0},
            {"backend": "dsh", "step": "upgrade", "term": "z", "state": "running"}]}""").jsonObject)
        assertEquals(MirrorEvent.AgentSetups(listOf(AgentSetup("dsh", "install", "a", "", AgentSetup.State.Done, 0))), event)
        assertEquals(MirrorEvent.AgentSetups(emptyList()), MirrorEvent.decode(json("""{"type": "agentSetups", "setups": "garbled"}""").jsonObject))
    }

    @Test fun `the latest run of a step is the one shown and Node js belongs to the computer`() {
        val setups = listOf(item("old", AgentSetup.State.Failed), item("new", AgentSetup.State.Running), item("node", AgentSetup.State.Running, "", "node"))
        assertEquals("new", setups.latest("install", "dsh")?.term)
        assertEquals("node", setups.latest("node", "claude")?.term)
        assertNull(setups.latest("install", "claude"))
        assertTrue(item("x", AgentSetup.State.NeedsInput).isLive && !item("x", AgentSetup.State.Done).isLive)
    }

    @Test fun `a row says how a run stands and the sheet opens on no finished run`() {
        assertEquals("Installing…", item("a", AgentSetup.State.Running).statusPhrase)
        assertEquals("Needs your input", item("a", AgentSetup.State.NeedsInput).statusPhrase)
        assertEquals("Couldn't install", item("a", AgentSetup.State.Failed).statusPhrase)
        assertNull(item("a", AgentSetup.State.Done).statusPhrase)
        assertTrue(item("a", AgentSetup.State.Running).opensSheet && item("a", AgentSetup.State.Failed).opensSheet)
        // A finished run makes way for a new one.
        assertFalse(item("a", AgentSetup.State.Done).opensSheet)
    }

    @Test fun `a notice comes once a run ends or asks something, not again for the same state`() {
        val before = listOf(item("a", AgentSetup.State.Running), item("b", AgentSetup.State.Running, "other"))
        val after = listOf(item("a", AgentSetup.State.Done), item("b", AgentSetup.State.NeedsInput, "other"))
        assertEquals(listOf("a" to AgentSetup.State.Done, "b" to AgentSetup.State.NeedsInput), after.noticed(before).map { it.term to it.state })
        assertEquals(emptyList<AgentSetup>(), after.noticed(after))
        assertEquals(emptyList<AgentSetup>(), listOf(item("c", AgentSetup.State.Running)).noticed(emptyList()))
    }

    @Test fun `the sheet says preparing, installing, needs your input, installed or could not install`() {
        fun phase(error: String? = null, exitCode: Int? = null, state: AgentSetup.State? = null, printed: Boolean = false) =
            InstallPhase.of(error, exitCode, state, printed)
        assertEquals(InstallPhase.Preparing, phase())
        assertEquals(InstallPhase.Installing, phase(state = AgentSetup.State.Running, printed = true))
        assertEquals(InstallPhase.NeedsInput, phase(state = AgentSetup.State.NeedsInput, printed = true))
        assertEquals(InstallPhase.Done, phase(exitCode = 0))
        // The terminal knows it ended before the host says so.
        assertEquals(InstallPhase.Failed, phase(exitCode = 1, state = AgentSetup.State.Running))
        assertEquals(InstallPhase.Failed, phase(error = "that terminal is gone"))
        assertEquals(InstallPhase.Done, phase(state = AgentSetup.State.Done))
        assertEquals("It stopped with error {code}. The log is in Details.", InstallPhase.Failed.texts(3).second)
        assertEquals("It stopped. The log is in Details.", InstallPhase.Failed.texts(null).second)
        assertTrue(InstallPhase.NeedsInput.isLive && !InstallPhase.Failed.isLive)
    }

    @Test fun `terminal output reads as text, its last line past the command banner`() {
        val raw = "\u001b[1m$ npm install -g x\u001b[0m\r\n\u001b]0;npm\u0007added 3 packages\r\n⠋\r⠙\r\n"
        assertEquals("$ npm install -g x\nadded 3 packages\n⠙", TermText.plain(raw))
        assertEquals("added 3 packages", TermText.lastLine(raw))
        assertEquals("", TermText.lastLine("\u001b[2K$ npm install -g x\r\n"))
    }

    @Test fun `leaving an install stops watching it but leaves it running on the computer`() = runTest {
        val closed = mutableListOf<String>()
        val transport = object : SetupTerminalTransport {
            override suspend fun setup(cols: Int, rows: Int) = "install-term"
            override fun output(term: String) = flow<TerminalEvent> { emit(TerminalEvent.Output("$ npm i\r\nfetching packages\r\n".toByteArray())); awaitCancellation() }
            override suspend fun input(term: String, bytes: ByteArray) {}
            override suspend fun resize(term: String, cols: Int, rows: Int) {}
            override suspend fun close(term: String) { closed.add(term) }
        }
        val session = SetupTerminalSession(backgroundScope, transport, keepsRunning = true)
        val sink = object : TerminalSink {
            override suspend fun write(bytes: ByteArray) {}
            override fun reset() {}
            override fun input(enabled: Boolean) {}
        }
        session.attach(sink); runCurrent()
        assertEquals("install-term", session.state.value.term)
        assertEquals("fetching packages", session.state.value.latest)
        assertEquals("$ npm i\nfetching packages", session.plainLog())
        session.closeAndJoin()
        assertEquals(emptyList<String>(), closed)
    }
}
