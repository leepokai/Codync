package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.Entry
import com.codync.android.core.MirrorEvent
import com.codync.android.core.OlderThread
import com.codync.android.core.OlderThreads
import com.codync.android.core.OutgoingFile
import com.codync.android.core.SendStatus
import com.codync.android.core.WireJson
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import java.util.UUID
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RecalledThreadOutboxTest {
    private val computer = Computer("AAAAAAAAAAAAAAAAAAAAAA", "Studio", "fixture")
    private val task = WorkTask("task", "Task", WorkStatus.Working, thread = "original-thread", talk = true)
    private val thread = requireNotNull(task.thread)
    private val bot = Bot("bot", "Bot", work = listOf(task))
    private val target = ThreadDraftTarget(computer.id, "host", bot.id, task.id, thread)
    private val draft = ComposerDraft(target.draftKey, "  Edit with files  ", files = listOf(
        OutgoingFile("outgoing/local-file", "notes.txt", 5), OutgoingFile("", "original.bin", 3, "original-upload"),
    ), pasted = listOf("Edit"), threadRecalls = listOf(ThreadDraftRecall(target, "original-entry", 3)))
    private val attempt = draft.asThreadAttempt(40)
    private val replacement = task.copy(thread = "replacement", talk = false)

    private fun reopened(): AppState {
        val disk = WireJson.decodeFromString<ComposerDraft>(WireJson.encodeToString(ComposerDraft.serializer(), attempt))
        return AppState(computer, drafts = mapOf(disk.botId to disk), bots = listOf(bot), threadEntries = mapOf(thread to emptyList()))
            .restoringThreadAttempts()
    }

    private fun AppState.connected(host: String = target.hostId) = copy(loading = false, historyHostId = host,
        historyStream = UUID.randomUUID(), historySnapshotEpoch = threadHistoryEpoch)

    private fun replaced() = reopened().connected().copy(bots = listOf(bot.copy(work = listOf(replacement))))

    private fun AppState.reviewScope() = movedThreadEditScope(bot.id, task.id, requireNotNull(replacement.thread))

    private fun receipt(status: String = "queued", threadId: String = thread, nonce: String = draft.nonce) =
        Entry("receipt", 4, threadId, 11, "user", createdAt = 40, data = buildJsonObject {
            put("clientNonce", nonce); put("status", status)
        })

    @Test fun `a fresh store restores the saved edit as failed and only shows it in the original scope`() {
        val store = reopened()
        val restored = store.threadSends.getValue(task.id).single()
        assertEquals(SendStatus.Failed, restored.status)
        assertEquals(draft.nonce, restored.nonce)
        assertEquals(draft.text.trim(), restored.text)
        assertEquals(draft.files, restored.files)
        assertEquals(draft.pasted, restored.pasted)
        assertNull(store.drafts[draft.botId])
        assertFalse(store.matchesThreadSendTarget(target))
        val current = store.connected()
        assertEquals(listOf(restored), current.visibleThreadSends(bot.id, task.id, thread))
        assertTrue(current.visibleThreadSends(bot.id, task.id, "replacement").isEmpty())
        assertTrue(current.visibleThreadSends("other-bot", task.id, thread).isEmpty())
        assertTrue(store.connected("other-host").visibleThreadSends(bot.id, task.id, thread).isEmpty())
        assertTrue(current.copy(computer = computer.copy(id = "BBBBBBBBBBBBBBBBBBBBBB"))
            .visibleThreadSends(bot.id, task.id, thread).isEmpty())
    }

    @Test fun `only an accepted matching receipt in the original scope clears a recovered edit`() {
        val store = reopened().connected()
        fun page(state: AppState, vararg entries: Entry, accepted: Boolean = true) =
            state.receivingThreadHistory(thread, state.threadHistoryEpoch, entries.toList(), accepted)
        val accepted = receipt()
        val removed = accepted.copy(rev = accepted.rev + 1, data = JsonObject(accepted.data + ("removed" to JsonPrimitive(true))))
        val kept = listOf(page(store), page(store, receipt("failed")), page(store, receipt("cancelled")),
            page(store, receipt(nonce = "other")), page(store, receipt(threadId = "replacement")),
            page(store, accepted, removed), page(store, accepted, accepted = false), page(store.connected("other-host"), accepted),
            page(store.copy(bots = listOf(bot.copy(work = listOf(task.copy(thread = "replacement"))))), receipt()))
        for (state in kept) {
            assertEquals(attempt, state.threadAttempt(draft.nonce))
            assertEquals(store.threadSends, state.threadSends)
        }
        for (state in listOf(page(store, receipt()), store.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread, receipt("sent")))))) {
            assertNull(state.threadAttempt(draft.nonce))
            assertNull(state.threadSends[task.id])
        }
        assertEquals(store, store.withoutThreadSend("other-task", draft.nonce))
        assertTrue(store.withoutThreadSend(task.id, draft.nonce).drafts.isEmpty())
    }

    @Test fun `only the replacement of the same task can review the original text and files without a pending row`() {
        val current = replaced()
        val scope = requireNotNull(current.reviewScope())
        assertEquals(listOf(attempt), current.movedThreadEdits(scope))
        assertTrue(current.visibleThreadSends(bot.id, task.id, replacement.thread).isEmpty())
        val original = reopened().connected()
        assertTrue(original.movedThreadEdits(requireNotNull(original.movedThreadEditScope(bot.id, task.id, thread))).isEmpty())
        val sending = current.threadSends.getValue(task.id).single().copy(status = SendStatus.Sending)
        assertTrue(current.holdingThreadSend(task.id, sending).movedThreadEdits(scope).isEmpty())
    }

    @Test fun `other or stale accepted scopes cannot review or delete the saved edit`() {
        val otherTask = replacement.copy(id = "other-task", thread = "other-thread")
        val otherBot = bot.copy(id = "other-bot", work = listOf(replacement))
        val current = replaced().copy(bots = listOf(bot.copy(work = listOf(replacement, otherTask)), otherBot))
        val scope = requireNotNull(current.reviewScope())
        val unrelated = listOf(
            requireNotNull(current.movedThreadEditScope(bot.id, otherTask.id, requireNotNull(otherTask.thread))),
            requireNotNull(current.movedThreadEditScope(otherBot.id, task.id, requireNotNull(replacement.thread))),
        )
        for (other in unrelated) {
            assertTrue(current.movedThreadEdits(other).isEmpty())
            assertEquals(current, current.discardingMovedThreadEdit(other, draft.nonce))
        }

        for (other in listOf(current.connected("other-host"), current.copy(computer = computer.copy(id = "BBBBBBBBBBBBBBBBBBBBBB")))) {
            val otherScope = requireNotNull(other.reviewScope())
            assertTrue(other.movedThreadEdits(otherScope).isEmpty())
            assertEquals(other, other.discardingMovedThreadEdit(otherScope, draft.nonce))
        }

        val older = OlderThreads(threads = listOf(OlderThread(bot.id, replacement)))
        val archived = current.copy(bots = listOf(bot.copy(work = emptyList())), olderThreads = older)
        assertEquals(listOf(attempt), archived.movedThreadEdits(scope))
        val stale = listOf(current.connected(), current.resetConversationHistory(), current.copy(historyStream = null),
            current.copy(historyHostId = ""), current.copy(bots = listOf(bot.copy(deleted = true))),
            current.copy(bots = listOf(bot)), archived.copy(olderThreads = older.restarted()))
        for (other in stale) {
            assertTrue(other.movedThreadEdits(scope).isEmpty())
            assertEquals(other, other.discardingMovedThreadEdit(scope, draft.nonce))
        }
    }

    @Test fun `deleting one moved edit leaves the replacement composer and other attempts alone`() {
        val other = draft.copy(nonce = UUID.randomUUID().toString(), text = "Another saved edit").asThreadAttempt(41)
        val fresh = ComposerDraft(target.draftKey, "New replacement draft", files = draft.files.take(1))
        val current = replaced().copy(drafts = mapOf(attempt.botId to attempt, other.botId to other, fresh.botId to fresh))
            .restoringThreadAttempts()
        val scope = requireNotNull(current.reviewScope())
        assertEquals(current, current.discardingMovedThreadEdit(scope, fresh.nonce))
        val deleted = current.discardingMovedThreadEdit(scope, draft.nonce)
        assertEquals(mapOf(other.botId to other, fresh.botId to fresh), deleted.drafts)
        assertEquals(listOf(other), deleted.movedThreadEdits(scope))
        assertTrue(deleted.visibleThreadSends(bot.id, task.id, replacement.thread).isEmpty())
    }

    @Test fun `a replacement nonce that never reached the pinned write does not take over the held edit`() {
        val store = reopened().connected().copy(threadSendEvidence = mapOf(draft.nonce to ThreadSendEvidence.Removed))
        val original = store.threadSends.getValue(task.id).single()
        val sync = requireNotNull(store.threadRetrySync())
        val candidate = UUID.randomUUID().toString()
        val prepared = store.retryingThreadSend(task.id, draft.nonce).preparingThreadRetry(task.id, draft.nonce, sync, candidate)
        val fresh = prepared.threadSends.getValue(task.id).single()
        assertEquals(candidate, fresh.nonce)
        assertEquals(draft.files, prepared.threadAttempt(candidate)?.files)
        val reset = prepared.resetConversationHistory()
        val reverted = reset.restoringUnsentThreadRetry(task.id, fresh, original, attempt, sync)
        assertEquals(listOf(original), reverted.threadSends[task.id])
        assertEquals(attempt, reverted.threadAttempt(draft.nonce))
        assertNull(reverted.threadAttempt(candidate))
        assertNull(reverted.threadSendEvidence[draft.nonce])
    }
}
