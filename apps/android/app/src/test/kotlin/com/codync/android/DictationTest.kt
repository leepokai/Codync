package com.codync.android

import android.content.ContextWrapper
import com.codync.android.core.DictationText
import com.codync.android.core.MicSource
import com.codync.android.core.VoiceProvider
import java.io.IOException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.Assert.*
import org.junit.Test

/** Dictation through a provider (iOS `DictationTests`): the computer's answers and the microphone are the test's. */
class DictationTest {
    /** The phone's microphone, hearing what the test plays it. */
    private class Mic : MicSource {
        var heard: ((ByteArray, Float) -> Unit)? = null
        var stopped = false
        override suspend fun start(frames: (ByteArray, Float) -> Unit, failed: () -> Unit) { heard = frames }
        override suspend fun stop() { stopped = true }
    }

    /** A call to the computer that waits for the test's answer. */
    private class Pending<T> {
        val answer = CompletableDeferred<T>()
        var calls = 0; private set
        suspend fun call(): T { calls++; return answer.await() }
    }

    /** Dictation with OpenAI picked, on a scope the test cancels when it's done. */
    private fun dictating(key: Pending<Boolean>? = null, transcript: Pending<String> = Pending(), mic: Mic = Mic(),
        ended: MutableList<AnalyticsEvent.DictationEnded> = mutableListOf(),
        body: suspend (Dictation, DictationService, CoroutineScope) -> Unit) = runBlocking {
        val scope = CoroutineScope(coroutineContext + Job(coroutineContext[Job]))
        val service = DictationService(VoiceProvider.OpenAI, { key?.call() ?: true }, { mic }, { _, _ -> transcript.call() }, ended = { ended += it })
        try { body(Dictation(object : ContextWrapper(null) {}, scope, clock = { 0L }), service, scope) } finally { scope.cancel() }
    }

    private suspend fun until(check: () -> Boolean): Boolean {
        repeat(1_000) { if (check()) return true; yield() }
        return check()
    }

    /** Records [bytes] of what [mic] hears and taps the bar's stop; the transcript changes the box through [edit]. */
    private suspend fun Dictation.dictate(bytes: Int, mic: Mic, service: DictationService, edit: ((String) -> String) -> Unit) {
        start("", service, edit)
        assertTrue(until { listening })
        mic.heard?.invoke(ByteArray(bytes), 0.5f)
        assertTrue(until { level > 0 })
        finish()
    }

    @Test fun `a first sound that comes late is reported once`() {
        fun late(wait: Long): List<Long> {
            val reported = mutableListOf<Long>(); val mic = Mic(); var now = 0L
            runBlocking {
                val scope = CoroutineScope(coroutineContext + Job(coroutineContext[Job]))
                val service = DictationService(VoiceProvider.OpenAI, { true }, { mic }, { _, _ -> "" }, { reported += it }, { })
                val dictation = Dictation(object : ContextWrapper(null) {}, scope, clock = { now })
                dictation.start("", service) { }
                assertTrue(until { dictation.listening })
                for (level in listOf(0.5f, 0.7f)) {
                    now += wait
                    mic.heard?.invoke(ByteArray(2), level)
                    // The main thread gets to the sound only later: that isn't the microphone being late.
                    now += 10_000
                    assertTrue(until { dictation.level == level })
                }
                dictation.stop()
                scope.cancel()
            }
            return reported
        }
        assertEquals(listOf(SOUND_LATE_MS), late(SOUND_LATE_MS))
        assertEquals(emptyList<Long>(), late(SOUND_LATE_MS - 1))
    }

    @Test fun `a recording is transcribed after what the box holds then`() {
        val transcript = Pending<String>(); val mic = Mic()
        dictating(transcript = transcript, mic = mic) { dictation, service, _ ->
            var box = "Fix the bug"
            dictation.dictate(DictationText.MIN_BYTES, mic, service) { box = it(box) }
            assertTrue(dictation.transcribing && !dictation.listening && mic.stopped)
            assertTrue(until { transcript.calls == 1 })
            box += " now"
            transcript.answer.complete("in the parser")
            assertTrue(until { !dictation.transcribing })
            assertEquals("Fix the bug now in the parser", box)
            assertNull(dictation.failure)
        }
    }

    @Test fun `a send while dictating waits for the transcript, and a second send waits too`() {
        val transcript = Pending<String>(); val mic = Mic()
        dictating(transcript = transcript, mic = mic) { dictation, service, _ ->
            var box = "A"; val sent = mutableListOf<String>()
            dictation.start(box, service) { box = it(box) }
            assertTrue(until { dictation.listening })
            mic.heard?.invoke(ByteArray(DictationText.MIN_BYTES), 0.5f)
            assertTrue(until { dictation.level > 0 })
            dictation.finishToSend { sent += box }
            dictation.finishToSend { sent += box }
            assertTrue(until { transcript.calls == 1 })
            assertTrue(sent.isEmpty())
            transcript.answer.complete("and the follow-up")
            assertTrue(until { sent.isNotEmpty() })
            assertEquals(listOf("A and the follow-up"), sent)
        }
    }

    @Test fun `a send goes when the box is folded while it waits, and one after the fold goes in its place`() {
        for (sendFirst in listOf(true, false)) {
            val transcript = Pending<String>(); val mic = Mic()
            dictating(transcript = transcript, mic = mic) { dictation, service, _ ->
                var box = "A"; val done = mutableListOf<String>()
                dictation.start(box, service) { box = it(box) }
                assertTrue(until { dictation.listening })
                mic.heard?.invoke(ByteArray(DictationText.MIN_BYTES), 0.5f)
                assertTrue(until { dictation.level > 0 })
                val send = { dictation.finishToSend { done += "sent: $box" } }
                val fold = { dictation.finishToFold { done += "folded" } }
                for (press in if (sendFirst) listOf(send, fold) else listOf(fold, send)) press()
                assertTrue(until { transcript.calls == 1 })
                transcript.answer.complete("and the follow-up")
                assertTrue(until { done.isNotEmpty() })
                assertEquals(listOf("sent: A and the follow-up"), done)
            }
        }
    }

    @Test fun `folding the box waits for the transcript, which stays in it`() {
        val transcript = Pending<String>(); val mic = Mic()
        dictating(transcript = transcript, mic = mic) { dictation, service, _ ->
            var box = "A"; val folded = mutableListOf<String>()
            dictation.start(box, service) { box = it(box) }
            assertTrue(until { dictation.listening })
            mic.heard?.invoke(ByteArray(DictationText.MIN_BYTES), 0.5f)
            assertTrue(until { dictation.level > 0 })
            dictation.finishToFold { folded += box }
            assertTrue(until { transcript.calls == 1 })
            assertTrue(folded.isEmpty())
            transcript.answer.complete("and the follow-up")
            assertTrue(until { folded.isNotEmpty() })
            assertEquals(listOf("A and the follow-up"), folded)
        }
    }

    @Test fun `a send while dictating sends nothing when transcription fails`() {
        val transcript = Pending<String>(); val mic = Mic()
        dictating(transcript = transcript, mic = mic) { dictation, service, _ ->
            var sent = false
            dictation.start("A", service) { }
            assertTrue(until { dictation.listening })
            mic.heard?.invoke(ByteArray(DictationText.MIN_BYTES), 0.5f)
            assertTrue(until { dictation.level > 0 })
            dictation.finishToSend { sent = true }
            assertTrue(until { transcript.calls == 1 })
            transcript.answer.completeExceptionally(IOException("The computer is offline."))
            assertTrue(until { !dictation.transcribing })
            assertFalse(sent)
            assertEquals("The computer is offline.", dictation.failure)
        }
    }

    @Test fun `a transcript arriving after a stop is dropped, with the send waiting for it`() {
        val transcript = Pending<String>(); val mic = Mic()
        dictating(transcript = transcript, mic = mic) { dictation, service, _ ->
            var box = "Fix the bug"; var sent = false
            dictation.start(box, service) { box = it(box) }
            assertTrue(until { dictation.listening })
            mic.heard?.invoke(ByteArray(DictationText.MIN_BYTES), 0.5f)
            assertTrue(until { dictation.level > 0 })
            dictation.finishToSend { sent = true }
            assertTrue(until { transcript.calls == 1 })
            dictation.stop()
            assertFalse(dictation.transcribing)
            transcript.answer.complete("too late")
            repeat(10) { yield() }
            assertEquals("Fix the bug", box)
            assertFalse(sent)
            assertTrue(dictation.failure == null && !dictation.transcribing)
        }
    }

    @Test fun `a discarded recording leaves the box to the user, and its transcript and the send waiting for it never come`() {
        for (whileTranscribing in listOf(true, false)) {
            val transcript = Pending<String>(); val mic = Mic(); val ended = mutableListOf<AnalyticsEvent.DictationEnded>()
            dictating(transcript = transcript, mic = mic, ended = ended) { dictation, service, _ ->
                var box = "Fix the bug"; var sent = false
                dictation.start(box, service) { box = it(box) }
                assertTrue(until { dictation.listening })
                mic.heard?.invoke(ByteArray(DictationText.MIN_BYTES), 0.5f)
                assertTrue(until { dictation.level > 0 })
                box += " today"
                if (whileTranscribing) {
                    dictation.finishToSend { sent = true }
                    assertTrue(until { transcript.calls == 1 })
                }
                dictation.discard()
                assertTrue(!dictation.busy && mic.stopped)
                transcript.answer.complete("too late")
                repeat(10) { yield() }
                assertEquals(if (whileTranscribing) 1 else 0, transcript.calls)
                assertEquals("Fix the bug today", box)
                assertTrue(!sent && dictation.failure == null)
                val during = if (whileTranscribing) DictationPhase.Transcribing else DictationPhase.Listening
                assertEquals(listOf(AnalyticsEvent.DictationEnded(DictationOutcome.Discarded, during, VoiceProvider.OpenAI)), ended)
            }
        }
    }

    @Test fun `a dictation reports once how it ended, a send asked for while a stop waits included`() {
        val transcript = Pending<String>(); val mic = Mic(); val ended = mutableListOf<AnalyticsEvent.DictationEnded>()
        dictating(transcript = transcript, mic = mic, ended = ended) { dictation, service, _ ->
            dictation.dictate(DictationText.MIN_BYTES, mic, service) { }
            dictation.finishToSend { }
            assertTrue(ended.isEmpty())
            transcript.answer.complete("words")
            assertTrue(until { !dictation.busy })
            dictation.dictate(2, mic, service) { }
            dictation.start("", service) { }
            assertTrue(until { dictation.listening })
            dictation.stop()
            dictation.stop()
            assertEquals(listOf(DictationOutcome.Sent, DictationOutcome.Stopped, DictationOutcome.Interrupted), ended.map { it.outcome })
        }
    }

    @Test fun `a failed transcription says why`() {
        val transcript = Pending<String>(); val mic = Mic()
        dictating(transcript = transcript, mic = mic) { dictation, service, _ ->
            var box = "Fix the bug"
            dictation.dictate(DictationText.MIN_BYTES, mic, service) { box = it(box) }
            assertTrue(until { transcript.calls == 1 })
            transcript.answer.completeExceptionally(IOException("The computer is offline."))
            assertTrue(until { !dictation.transcribing })
            assertEquals("The computer is offline.", dictation.failure)
            assertEquals("Fix the bug", box)
        }
    }

    @Test fun `a tap of the mic sends nothing, and a send goes right away`() {
        val transcript = Pending<String>(); val mic = Mic()
        dictating(transcript = transcript, mic = mic) { dictation, service, _ ->
            var sent = false
            dictation.start("", service) { }
            assertTrue(until { dictation.listening })
            mic.heard?.invoke(ByteArray(DictationText.MIN_BYTES - 1), 0.5f)
            assertTrue(until { dictation.level > 0 })
            dictation.finishToSend { sent = true }
            repeat(10) { yield() }
            assertTrue(sent && !dictation.transcribing)
            assertEquals(0, transcript.calls)
        }
    }

    @Test fun `without the key it asks for settings and never opens the microphone`() {
        val key = Pending<Boolean>(); val mic = Mic()
        dictating(key = key, mic = mic) { dictation, service, _ ->
            dictation.start("", service) { }
            assertTrue(until { key.calls == 1 })
            key.answer.complete(false)
            assertTrue(until { dictation.needsKey })
            assertTrue(dictation.failure == null && !dictation.listening && mic.heard == null)
        }
    }

    @Test fun `an unreachable computer says why`() {
        val key = Pending<Boolean>(); val mic = Mic()
        dictating(key = key, mic = mic) { dictation, service, _ ->
            dictation.start("", service) { }
            assertTrue(until { key.calls == 1 })
            key.answer.completeExceptionally(IOException("The computer is offline."))
            assertTrue(until { dictation.failure != null })
            assertEquals("The computer is offline.", dictation.failure)
            assertTrue(!dictation.listening && mic.heard == null)
        }
    }

    @Test fun `a stop while the key is checked wins`() {
        for (answers in listOf(true, false)) {
            val key = Pending<Boolean>(); val mic = Mic()
            dictating(key = key, mic = mic) { dictation, service, _ ->
                dictation.start("", service) { }
                assertTrue(until { key.calls == 1 })
                dictation.stop()
                if (answers) key.answer.complete(true) else key.answer.completeExceptionally(IOException("Offline"))
                repeat(10) { yield() }
                assertTrue(!dictation.listening && mic.heard == null && dictation.failure == null)
            }
        }
    }

    @Test fun `the microphone stops with the box even after the box's scope is gone`() {
        val mic = Mic()
        dictating(mic = mic) { dictation, service, scope ->
            dictation.start("", service) { }
            assertTrue(until { dictation.listening })
            scope.cancel()
            dictation.stop()
            assertTrue(mic.stopped)
        }
    }
}
