package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.Entry
import com.codync.android.core.MirrorEvent
import com.codync.android.core.OlderThread
import com.codync.android.core.OlderThreads
import com.codync.android.core.OutgoingFile
import com.codync.android.core.ReplyQuote
import com.codync.android.core.SendStatus
import com.codync.android.core.ThreadSendOutcome
import com.codync.android.core.WireJson
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import java.util.UUID
import kotlin.io.path.createTempDirectory
import kotlinx.coroutines.runBlocking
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
    private val removal = ThreadSendEvidence.Removed("receipt")

    private fun reopened(saved: ComposerDraft = attempt): AppState {
        val disk = WireJson.decodeFromString<ComposerDraft>(WireJson.encodeToString(ComposerDraft.serializer(), saved))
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

    @Test fun `a parked recall stays read only when the original thread returns`() {
        val reply = ReplyQuote(id = "quoted-row", author = bot.id, text = "The selected excerpt", part = true)
        val back = Recalled(draft.text, draft.files.filter { it.upload != null }, reply, draft.pasted, null)
        val parked = back.asParkedThreadRecall(draft.threadRecalls.single())
        val active = reopened(parked).connected()
        val restored = active.copy(drafts = active.drafts + (draft.botId to draft), threadHistoryEpoch = 1, historySnapshotEpoch = 1)
        val scope = requireNotNull(restored.movedThreadEditScope(bot.id, task.id, thread))
        val restoredDraft = restored.movedThreadEdits(scope).single()
        assertEquals(parked, restoredDraft)
        assertEquals(reply, restoredDraft.threadRecalls.single().replyTo)
        assertTrue(restored.visibleThreadSends(bot.id, task.id, thread).isEmpty())
        assertNull(restored.threadAttempt(parked.nonce))
        assertEquals(draft, restored.drafts[draft.botId])

        val moved = active.copy(bots = listOf(bot.copy(work = listOf(replacement))))
        val oldScope = requireNotNull(moved.reviewScope())
        assertEquals(listOf(parked), moved.movedThreadEdits(oldScope))
        assertEquals(restored, restored.discardingMovedThreadEdit(oldScope, parked.nonce))
        for (other in listOf(moved.connected("other-host"),
            moved.copy(computer = computer.copy(id = "BBBBBBBBBBBBBBBBBBBBBB")),
            moved.copy(bots = listOf(bot.copy(work = listOf(replacement.copy(id = "other-task"))))))) {
            val otherTask = other.bots.single().work.single()
            val otherScope = requireNotNull(other.movedThreadEditScope(bot.id, otherTask.id, requireNotNull(otherTask.thread)))
            assertTrue(other.movedThreadEdits(otherScope).isEmpty())
        }
        assertEquals(mapOf(draft.botId to draft), restored.discardingMovedThreadEdit(scope, parked.nonce).drafts)
        assertEquals(mapOf(draft.botId to draft), restored.deletingBotThreadAttempts(computer.id, target.hostId, bot.id).drafts)
    }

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
        val failed = receipt("failed")
        val kept = listOf(page(store), page(store, receipt("cancelled")),
            page(store, receipt(nonce = "other")), page(store, receipt(threadId = "replacement")),
            page(store, accepted, removed), page(store, accepted, accepted = false), page(store.connected("other-host"), accepted),
            page(store, failed, accepted = false), page(store.connected("other-host"), failed),
            page(store.copy(bots = listOf(bot.copy(work = listOf(task.copy(thread = "replacement"))))), receipt()))
        for (state in kept) {
            assertEquals(attempt, state.threadAttempt(draft.nonce))
            assertEquals(store.threadSends, state.threadSends)
        }
        val observedFailure = page(store, failed)
        assertEquals(attempt.copy(threadEditFailure = ThreadEditFailure(failed.id, failed.rev)), observedFailure.threadAttempt(draft.nonce))
        assertEquals(store.threadSends, observedFailure.threadSends)
        for (state in listOf(page(store, receipt()), store.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread, receipt("sent")))))) {
            assertNull(state.threadAttempt(draft.nonce))
            assertNull(state.threadSends[task.id])
        }
        assertEquals(store, store.withoutThreadSend("other-task", draft.nonce))
        assertTrue(store.withoutThreadSend(task.id, draft.nonce).drafts.isEmpty())
    }

    @Test fun `repair drops a truncated local file and keeps intact attachments`() = runBlocking {
        val directory = createTempDirectory().toFile()
        try {
            val outgoing = AttachmentFiles.outgoingFolder(directory).apply { mkdir() }
            fun attachment(name: String, text: String): OutgoingFile {
                val file = outgoing.resolve(name).apply { writeText(text) }
                return OutgoingFile(file.path, name, file.length())
            }
            val truncated = attachment("short.txt", "hello")
            outgoing.resolve(truncated.name).writeText("hi")
            val healthy = attachment("healthy.txt", "hello")
            val empty = attachment("empty.txt", "")
            val remote = OutgoingFile("", "original.bin", 3, "original-upload")
            val saved = attempt.copy(files = listOf(truncated, healthy, empty, remote))

            assertEquals(listOf(healthy, empty, remote), saved.readableThreadEditFiles(directory))
        } finally {
            directory.deleteRecursively()
        }
    }

    @Test fun `an incomplete edit stays held without an exact current failure for every nonce`() {
        val prior = UUID.randomUUID().toString()
        val saved = attempt.copy(priorThreadSends = mapOf(prior to "prior-entry"),
            threadEditFailure = ThreadEditFailure("receipt", 11))
        val store = reopened(saved).connected()
        val sync = requireNotNull(store.threadRetrySync())
        val send = store.threadSends.getValue(task.id).single()
        val failed = receipt("failed")
        val earlier = receipt("failed", nonce = prior).copy(id = "prior-entry", seq = 3)
        val readable = saved.files.drop(1)
        val exact = listOf(failed, earlier)

        for (rows in listOf(emptyList(), listOf(failed), listOf(earlier), listOf(failed.copy(rev = 10), earlier),
            listOf(failed, earlier.copy(id = "unknown-entry")), listOf(failed, earlier.copy(botId = "replacement")),
            exact + receipt("pending"), exact + receipt("sending", nonce = prior).copy(id = earlier.id, rev = 12))) {
            assertEquals(store, store.recoveringIncompleteThreadEdit(task.id, send, saved, sync, ThreadRepairReceipts(rows), readable))
        }
        for (state in listOf(store.connected(), store.connected("other-host"), store.resetConversationHistory(),
            store.copy(threadEntries = mapOf(thread to listOf(receipt("pending").copy(rev = 12)))),
            store.copy(bots = listOf(bot.copy(work = listOf(task.copy(thread = "replacement"))))),
            store.holdingThreadSend(task.id, send.copy(status = SendStatus.Sending)))) {
            assertEquals(state, state.recoveringIncompleteThreadEdit(task.id, send, saved, sync, ThreadRepairReceipts(exact), readable))
        }
        val recovered = store.recoveringIncompleteThreadEdit(task.id, send, saved, sync, ThreadRepairReceipts(exact), readable)
        assertNull(recovered.threadAttempt(saved.nonce))
        assertNull(recovered.threadSends[task.id])
        val restored = recovered.drafts.getValue(target.draftKey)
        assertEquals(draft.text, restored.text)
        assertEquals(readable, restored.files)
        assertEquals(listOf(saved.files.first().name), restored.missingThreadEditFiles)
        assertEquals(draft.pasted, restored.pasted)
        assertEquals(draft.threadRecalls, restored.threadRecalls)
        assertTrue(restored.nonce != draft.nonce)
        assertEquals(mapOf(prior to earlier.id, saved.nonce to failed.id), restored.priorThreadSends)
        assertTrue(restored.repairedThreadEdit)
        assertNull(restored.threadEditFailure)
    }

    @Test fun `a saved explicit removal still needs a successful exact miss and no active copy`() {
        val prior = UUID.randomUUID().toString()
        val earlier = receipt("queued", nonce = prior).copy(id = "older", seq = 2, rev = 10)
        val saved = attempt.copy(priorThreadSends = mapOf(prior to earlier.id), priorThreadRemovals = setOf(prior))
        val failed = receipt("failed")
        val store = reopened(saved).connected()
        val sync = requireNotNull(store.threadRetrySync())
        val send = store.threadSends.getValue(task.id).single()
        val readable = saved.files.drop(1)
        val exact = ThreadRepairReceipts(listOf(failed), setOf(earlier.id))
        for (receipts in listOf(exact.copy(absentIds = emptySet()), exact.copy(rows = listOf(failed, earlier)),
            exact.copy(rows = listOf(failed, earlier.copy(botId = "wrong-thread"))))) {
            assertEquals(store, store.recoveringIncompleteThreadEdit(task.id, send, saved, sync, receipts, readable))
        }
        val legacy = saved.copy(priorThreadRemovals = emptySet())
        val withoutProof = store.copy(drafts = mapOf(legacy.botId to legacy))
        assertEquals(withoutProof, withoutProof.recoveringIncompleteThreadEdit(task.id, send, legacy, sync, exact, readable))

        val composer = store.recoveringIncompleteThreadEdit(task.id, send, saved, sync, exact, readable).drafts.getValue(target.draftKey)
        val reloaded = reopened(composer).connected()
        val repaired = reloaded.drafts.getValue(target.draftKey)
        assertEquals(mapOf(prior to earlier.id, saved.nonce to failed.id), repaired.priorThreadSends)
        assertEquals(setOf(prior), repaired.priorThreadRemovals)
        assertTrue(reloaded.hasClearPriorThreadReceipts(repaired, target, exact))
        assertFalse(reloaded.copy(threadEntries = mapOf(thread to listOf(earlier)))
            .hasClearPriorThreadReceipts(repaired, target, exact))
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
        val store = reopened().connected().copy(threadSendEvidence = mapOf(draft.nonce to removal))
        val original = store.threadSends.getValue(task.id).single()
        val sync = requireNotNull(store.threadRetrySync())
        val candidate = UUID.randomUUID().toString()
        val prepared = store.retryingThreadSend(task.id, draft.nonce).preparingThreadRetry(task.id, draft.nonce, sync, candidate)
        val fresh = prepared.threadSends.getValue(task.id).single()
        assertEquals(candidate, fresh.nonce)
        assertEquals(draft.files, prepared.threadAttempt(candidate)?.files)
        assertEquals(setOf(draft.nonce), prepared.threadAttempt(candidate)?.priorThreadRemovals)
        val reset = prepared.resetConversationHistory()
        val reverted = reset.restoringUnsentThreadRetry(task.id, fresh, original, attempt, sync, removal)
        assertEquals(listOf(original), reverted.threadSends[task.id])
        assertEquals(attempt, reverted.threadAttempt(draft.nonce))
        assertNull(reverted.threadAttempt(candidate))
        assertNull(reverted.threadSendEvidence[draft.nonce])
        val sameStream = prepared.restoringUnsentThreadRetry(task.id, fresh, original, attempt, sync, removal)
        assertEquals(store.drafts, sameStream.drafts)
        assertEquals(removal, sameStream.threadSendEvidence[draft.nonce])
    }

    @Test fun `an explicit retry rotates a confirmed failed edit and retains its exact outbox until written`() {
        val store = reopened().connected()
        val sync = requireNotNull(store.threadRetrySync())
        val failed = receipt("failed")
        val reply = store.retryingThreadSend(task.id, draft.nonce)
            .finishingThreadSend(task.id, draft.nonce, sync.epoch, ThreadSendOutcome.Sent(failed))
        val original = reply.threadSends.getValue(task.id).single()
        assertEquals(SendStatus.Failed, original.status)
        assertEquals(ThreadEditFailure(failed.id, failed.rev), reply.threadAttempt(draft.nonce)?.threadEditFailure)
        val visible = reply.receivingThreadHistory(thread, sync.epoch, listOf(failed), accepted = true)
        assertTrue(visible.visibleThreadEntries(bot.id, task.id, thread).isEmpty())
        val candidate = UUID.randomUUID().toString()
        val prepared = visible.retryingThreadSend(task.id, draft.nonce).preparingThreadRetry(task.id, draft.nonce, sync, candidate, failed)
        val fresh = prepared.threadSends.getValue(task.id).single()
        assertEquals(candidate, fresh.nonce)
        val record = requireNotNull(prepared.threadAttempt(candidate))
        assertEquals(mapOf(draft.nonce to failed.id), record.priorThreadSends)
        assertEquals(draft.files, record.files)
        assertEquals(draft.pasted, record.pasted)
        assertEquals(visible.drafts, prepared.restoringUnsentThreadRetry(task.id, fresh, original,
            requireNotNull(visible.threadAttempt(draft.nonce)), sync, null).drafts)

        val relaunched = reopened(record).connected()
        val restored = relaunched.receivingThreadRetryHistory(thread, candidate, listOf(receipt("queued").copy(rev = failed.rev - 1)))
        assertNull(restored.threadAttempt(candidate))
        assertNull(restored.threadSends[task.id])
    }

    @Test fun `missing uncertain stale or unaccepted failure never rotates an edited or ordinary send`() {
        val store = reopened().connected()
        val sync = requireNotNull(store.threadRetrySync())
        val candidate = UUID.randomUUID().toString()
        val retry = store.retryingThreadSend(task.id, draft.nonce)
        val failed = receipt("failed")
        val newer = failed.copy(rev = failed.rev + 1)
        val pending = receipt("pending")
        val cases = listOf(retry to null, retry to pending, retry to failed.copy(id = "local-fake"),
            retry to failed.copy(botId = "replacement"), retry to failed.copy(rev = 0),
            retry.copy(threadEntries = mapOf(thread to listOf(newer))) to failed,
            retry.copy(threadSendRemovals = mapOf(thread to mapOf(failed.id to newer.rev))) to failed,
            retry.copy(historyStream = null) to failed, retry.connected("other-host") to failed,
            retry.copy(drafts = emptyMap()) to failed)
        for ((state, row) in cases) {
            assertEquals(state, state.preparingThreadRetry(task.id, draft.nonce, sync, candidate, row))
        }
    }

    @Test fun `failed plan feedback is inconclusive while its task can try a fallback`() {
        val retry = reopened().connected().retryingThreadSend(task.id, draft.nonce)
        val sync = requireNotNull(retry.threadRetrySync())
        val candidate = UUID.randomUUID().toString()
        val row = receipt("failed").copy(updatedAt = 15, data = buildJsonObject {
            put("clientNonce", draft.nonce); put("status", "failed")
            put("planFeedback", buildJsonObject { put("botId", bot.id); put("taskId", task.id) })
        })
        fun ended(at: Long) = retry.copy(bots = listOf(bot.copy(work = listOf(task.copy(status = WorkStatus.Failed, endedAt = at)))))
        assertEquals(retry, retry.preparingThreadRetry(task.id, draft.nonce, sync, candidate, row))
        assertEquals(ended(14), ended(14).preparingThreadRetry(task.id, draft.nonce, sync, candidate, row))
        assertEquals(candidate, ended(16).preparingThreadRetry(task.id, draft.nonce, sync, candidate, row).threadSends.getValue(task.id).single().nonce)
    }

    @Test fun `the saved replacement can recover either delivered nonce after a crash before the write`() {
        val store = reopened().connected().copy(threadSendEvidence = mapOf(draft.nonce to removal))
        val candidate = UUID.randomUUID().toString()
        val prepared = store.retryingThreadSend(task.id, draft.nonce)
            .preparingThreadRetry(task.id, draft.nonce, requireNotNull(store.threadRetrySync()), candidate)
        val relaunched = reopened(requireNotNull(prepared.threadAttempt(candidate))).connected()
        assertEquals(draft.files, relaunched.threadAttempt(candidate)?.files)
        fun page(state: AppState, entry: Entry, accepted: Boolean = true) =
            state.receivingThreadHistory(thread, state.threadHistoryEpoch, listOf(entry), accepted)
        for (nonce in listOf(draft.nonce, candidate)) {
            val sent = receipt("sent", nonce = nonce)
            val removed = sent.copy(data = JsonObject(sent.data + ("removed" to JsonPrimitive(true))))
            val failed = receipt("failed", nonce = nonce).copy(id = if (nonce == candidate) "replacement-receipt" else "receipt")
            for (kept in listOf(page(relaunched, sent, accepted = false), page(relaunched.connected("other-host"), sent),
                page(relaunched.copy(computer = computer.copy(id = "BBBBBBBBBBBBBBBBBBBBBB")), sent),
                page(relaunched.copy(bots = listOf(bot.copy(work = listOf(task.copy(id = "other-task"))))), sent),
                page(relaunched, sent.copy(botId = "other-thread")), page(relaunched, removed),
                page(relaunched, failed, accepted = false), page(relaunched, receipt("cancelled", nonce = nonce)))) {
                assertEquals(relaunched.threadSends, kept.threadSends)
                assertEquals(relaunched.drafts, kept.drafts)
            }
            val failure = if (nonce == candidate) ThreadEditFailure(failed.id, failed.rev) else null
            val observedFailure = page(relaunched, failed)
            assertEquals(relaunched.threadAttempt(candidate)?.copy(threadEditFailure = failure), observedFailure.threadAttempt(candidate))
            assertEquals(relaunched.threadSends, observedFailure.threadSends)
            val restored = page(relaunched, sent)
            assertNull(restored.threadSends[task.id])
            assertNull(restored.threadAttempt(candidate))
        }
        val another = UUID.randomUUID().toString()
        val next = relaunched.copy(threadSendEvidence = mapOf(candidate to ThreadSendEvidence.Removed("replacement-entry")))
            .retryingThreadSend(task.id, candidate).preparingThreadRetry(task.id, candidate, requireNotNull(relaunched.threadRetrySync()), another)
        assertEquals(mapOf(draft.nonce to "receipt", candidate to "replacement-entry"), next.threadAttempt(another)?.priorThreadSends)
        assertNull(page(reopened(requireNotNull(next.threadAttempt(another))).connected(), receipt("sent")).threadAttempt(another))
    }

    @Test fun `bot deletion removes only the target host and bots saved edits not ordinary pending sends`() {
        val otherBot = attempt.copy(nonce = UUID.randomUUID().toString(),
            threadRecalls = listOf(ThreadDraftRecall(target.copy(botId = "other"), "entry", 3))).asThreadAttempt(40)
        val otherHost = attempt.copy(nonce = UUID.randomUUID().toString(),
            threadRecalls = listOf(ThreadDraftRecall(target.copy(hostId = "other"), "entry", 3))).asThreadAttempt(40)
        val pending = reopened().threadSends.getValue(task.id).single().copy(nonce = "plain")
        val state = reopened().copy(drafts = listOf(attempt, otherBot, otherHost, draft).associateBy { it.botId })
            .restoringThreadAttempts().holdingThreadSend(task.id, pending)
        val deleted = state.deletingBotThreadAttempts(computer.id, target.hostId, bot.id)
        assertEquals(listOf(otherBot, otherHost, draft).associateBy { it.botId }, deleted.drafts)
        assertEquals(setOf(otherBot.nonce, otherHost.nonce, pending.nonce), deleted.threadSends.getValue(task.id).map { it.nonce }.toSet())
    }
}
