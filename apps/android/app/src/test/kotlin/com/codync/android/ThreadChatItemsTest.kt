package com.codync.android

import com.codync.android.core.Computer
import com.codync.android.core.Entry
import com.codync.android.core.MirrorEvent
import com.codync.android.core.OutgoingFile
import com.codync.android.core.PendingSend
import com.codync.android.core.SendStatus
import com.codync.android.core.ThreadSendOutcome
import com.codync.android.core.queue
import com.codync.android.core.threadTranscript
import java.util.UUID
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ThreadChatItemsTest {
    private fun entry(id: String, at: Long, kind: String, botId: String = "thread-1", data: JsonObject = JsonObject(emptyMap())) =
        Entry(id, at, botId, 1, kind, createdAt = at, data = data)

    private fun rows(items: List<ChatItem>) = items.mapNotNull {
        when (it) {
            is ChatItem.Message -> it.entry.id
            is ChatItem.Pending -> it.send.nonce
            else -> null
        }
    }

    private fun AppState.forSettledRetry(taskId: String, nonce: String): AppState {
        val settled = retryingThreadSend(taskId, nonce).copy(
            loading = false, historyStream = UUID.randomUUID(), historySnapshotEpoch = threadHistoryEpoch,
        )
        return settled.preparingThreadRetry(taskId, nonce, requireNotNull(settled.threadRetrySync()), "fresh")
            .copy(loading = loading, historyStream = historyStream, historySnapshotEpoch = historySnapshotEpoch)
    }

    @Test fun `a restored thread reloads its history and keeps the phone's pending send`() {
        val pending = PendingSend("n1", "b", "Still on this phone", 40)
        val state = AppState(
            Computer("fixture", "Studio", "fixture"),
            threadEntries = mapOf("thread-1" to listOf(entry("discarded", 30, "agent").copy(rev = 125))),
            threadSends = mapOf("task-1" to listOf(pending)),
        )

        assertEquals(state, state.resetConversationHistory(125))
        val restored = state.resetConversationHistory(24)
        assertEquals(mapOf("thread-1" to emptyList<Entry>()), restored.threadEntries)
        assertEquals(state.threadSends, restored.threadSends)
        assertEquals(state.threadHistoryEpoch + 1, restored.threadHistoryEpoch)
    }

    @Test fun `an old thread reply cannot replace a restored transcript or erase its retry copy`() {
        val send = PendingSend("n1", "b", "Original", 40, expectedThreadId = "thread-1",
            files = listOf(OutgoingFile("report-path", "report.bin", 3)))
        val receipt = entry("old-ack", 40, "user", data = buildJsonObject { put("clientNonce", send.nonce) }).copy(rev = 125)
        val state = AppState(Computer("fixture", "Studio", "fixture"), threadEntries = mapOf("thread-1" to emptyList()))
            .holdingThreadSend("task-1", send)
            .receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged("thread-1", receipt)))
        val reply = ThreadSendOutcome.Sent(receipt)

        // An ordinary same-host hello doesn't invalidate the reply.
        val reconnected = state.resetConversationHistory(125).finishingThreadSend("task-1", send.nonce, state.threadHistoryEpoch, reply)
        assertEquals(emptyMap<String, List<PendingSend>>(), reconnected.threadSends)
        assertEquals(listOf(receipt), reconnected.threadEntries["thread-1"])

        val restored = state.resetConversationHistory(24)
        val unrelated = receipt.copy(id = "unrelated", seq = 39, rev = 20, createdAt = 39, data = buildJsonObject { put("clientNonce", "n2") })
        val otherThread = receipt.copy(id = "other-thread", rev = 21, botId = "thread-2")
        val removed = receipt.copy(id = "removed", rev = 21, data = buildJsonObject { put("clientNonce", send.nonce); put("removed", true) })
        val reloaded = restored.copy(threadEntries = mapOf("thread-1" to listOf(unrelated, removed), "thread-2" to listOf(otherThread)))
        val failed = reloaded.finishingThreadSend("task-1", send.nonce, state.threadHistoryEpoch, reply)
        assertEquals(listOf(send.copy(status = SendStatus.Failed)), failed.threadSends["task-1"])
        assertEquals(reloaded.threadEntries, failed.threadEntries)
        assertEquals(listOf("unrelated", send.nonce),
            rows(threadChatItems(failed.threadEntries.getValue("thread-1"), emptyList(), "thread-1", failed.threadSends.getValue("task-1"), live = true)))

        val savedInBackup = receipt.copy(rev = 22)
        val paged = reloaded.receivingThreadHistory("thread-1", restored.threadHistoryEpoch, listOf(savedInBackup))
            .finishingThreadSend("task-1", send.nonce, state.threadHistoryEpoch, reply)
        assertEquals(listOf(send.copy(status = SendStatus.Failed)), paged.threadSends["task-1"])
        assertEquals(listOf("unrelated", savedInBackup.id),
            rows(threadChatItems(paged.threadEntries.getValue("thread-1"), emptyList(), "thread-1", paged.threadSends.getValue("task-1"), live = true)))

        val live = listOf(MirrorEvent.ThreadEntryChanged("thread-1", savedInBackup))
        val current = reloaded.receivingThreadEvents(live)
        val confirmed = current.finishingThreadSend("task-1", send.nonce, state.threadHistoryEpoch, reply)
        assertEquals(emptyMap<String, List<PendingSend>>(), confirmed.threadSends)
        assertEquals(current.threadEntries, confirmed.threadEntries)
        assertEquals(confirmed, failed.receivingThreadEvents(live))
    }

    @Test fun `a matching history page cannot settle a send that failed without a reply`() {
        val send = PendingSend("n1", "b", "Original", 40, expectedThreadId = "thread-1")
        val receipt = entry("saved", 40, "user", data = buildJsonObject { put("clientNonce", send.nonce) }).copy(rev = 125)
        val state = AppState(Computer("fixture", "Studio", "fixture"), threadEntries = mapOf("thread-1" to emptyList()))
            .holdingThreadSend("task-1", send)
        val failed = send.copy(status = SendStatus.Failed)
        val paged = state.receivingThreadHistory("thread-1", state.threadHistoryEpoch, listOf(receipt))
            .finishingThreadSend("task-1", send.nonce, state.threadHistoryEpoch, ThreadSendOutcome.Failed(failed))
        assertEquals(listOf(failed), paged.threadSends["task-1"])

        val restored = paged.resetConversationHistory(124)
        assertEquals(listOf(failed), restored.threadSends["task-1"])
        assertEquals(emptyList<Entry>(), restored.threadEntries["thread-1"])
        val retry = restored.retryingThreadSend("task-1", send.nonce)
        assertEquals(listOf(send), retry.threadSends["task-1"])
        val confirmed = retry.finishingThreadSend("task-1", send.nonce, restored.threadHistoryEpoch, ThreadSendOutcome.Sent(receipt))
        assertEquals(emptyMap<String, List<PendingSend>>(), confirmed.threadSends)
        assertEquals(listOf(receipt), confirmed.threadEntries["thread-1"])
    }

    @Test fun `a live row superseded by a removal retains the retry copy`() {
        val send = PendingSend("n1", "b", "Original", 40, status = SendStatus.Failed, expectedThreadId = "thread-1")
        val receipt = entry("saved", 40, "user", data = buildJsonObject { put("clientNonce", send.nonce) }).copy(rev = 125)
        val removed = receipt.copy(rev = 126, data = buildJsonObject { put("removed", true) })
        val state = AppState(Computer("fixture", "Studio", "fixture"), threadSends = mapOf("task-1" to listOf(send)))
        val event = MirrorEvent.ThreadEntryChanged("thread-1", receipt)
        val open = state.copy(threadEntries = mapOf("thread-1" to listOf(removed)))

        assertEquals(open, open.receivingThreadEvents(listOf(event)))
        val batched = state.receivingThreadEvents(listOf(event, MirrorEvent.ThreadEntryChanged("thread-1", removed)))
        assertEquals(state.threadSends, batched.threadSends)
        assertEquals("fresh", batched.forSettledRetry("task-1", send.nonce).threadSends["task-1"]?.single()?.nonce)
    }

    @Test fun `removing an in flight receipt before a failed reply keeps its text and files`() {
        val thread = "thread-1"
        val task = "task-1"
        val send = PendingSend("n1", "b", "Original", 40, expectedThreadId = thread,
            files = listOf(OutgoingFile("report-path", "report.bin", 3)))
        val receipt = entry("saved", 40, "user", data = buildJsonObject { put("clientNonce", send.nonce) }).copy(rev = 125)
        val removed = receipt.copy(rev = 126, data = buildJsonObject { put("removed", true) })
        val failed = send.copy(status = SendStatus.Failed, error = "The reply did not arrive.")
        val state = AppState(Computer("fixture", "Studio", "fixture"), threadEntries = mapOf(thread to emptyList()))
            .holdingThreadSend(task, send)
        val observed = state.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread, receipt)))
        fun finish(current: AppState) = current.finishingThreadSend(task, send.nonce, state.threadHistoryEpoch,
            ThreadSendOutcome.Failed(failed)).threadSends[task].orEmpty()

        for (current in listOf(observed, observed.copy(threadEntries = emptyMap()))) {
            val stillConfirmed = current.receivingThreadEvents(listOf(
                MirrorEvent.ThreadEntryChanged(thread, removed.copy(rev = 124)),
                MirrorEvent.ThreadEntryChanged(thread, removed.copy(id = "another-row")),
                MirrorEvent.ThreadEntryChanged("another-thread", removed.copy(botId = "another-thread")),
            ))
            assertEquals(emptyList<PendingSend>(), finish(stillConfirmed))

            val revoked = stillConfirmed.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread, removed)))
            assertEquals(listOf(failed), finish(revoked))
            val awaitingRetry = revoked.finishingThreadSend(task, send.nonce, state.threadHistoryEpoch, ThreadSendOutcome.Failed(failed))
            assertEquals(listOf(send.copy(nonce = "fresh")), awaitingRetry.forSettledRetry(task, send.nonce).threadSends[task])
            val confirmedAgain = revoked.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread, receipt.copy(rev = 127))))
            assertEquals(emptyList<PendingSend>(), finish(confirmedAgain))
        }
    }

    @Test fun `editing an event-confirmed queued message before the send reply leaves no resend`() {
        val thread = "thread-1"
        val task = "task-1"
        val send = PendingSend("n1", "b", "Original", 40, expectedThreadId = thread,
            files = listOf(OutgoingFile("report-path", "report.bin", 3)))
        val queued = entry("saved", 40, "user", data = buildJsonObject {
            put("clientNonce", send.nonce); put("status", "queued"); put("text", send.text)
        }).copy(rev = 125)
        val state = AppState(Computer("fixture", "Studio", "fixture"), threadEntries = mapOf(thread to emptyList()))
            .holdingThreadSend(task, send)
        val queuedEvent = MirrorEvent.ThreadEntryChanged(thread, queued)
        val observed = state.receivingThreadEvents(listOf(queuedEvent))
        assertEquals(listOf(queued), threadTranscript(observed.threadEntries.getValue(thread)).queue(working = true))
        assertEquals(listOf(send), observed.threadSends[task])

        for (nonce in listOf(null, send.nonce)) {
            val recalled = queued.copy(rev = 126, data = buildJsonObject {
                nonce?.let { put("clientNonce", it) }; put("removed", true); put("recalled", 1710000000000L)
            })
            val recallEvent = MirrorEvent.ThreadEntryChanged(thread, recalled)
            for (edited in listOf(
                observed.receivingThreadEvents(listOf(recallEvent)),
                observed.copy(threadEntries = emptyMap()).receivingThreadEvents(listOf(recallEvent)),
                state.receivingThreadEvents(listOf(queuedEvent, recallEvent)),
            )) {
                for (reply in listOf(ThreadSendOutcome.Sent(queued), ThreadSendOutcome.Failed(send.copy(status = SendStatus.Failed)))) {
                    val settled = edited.finishingThreadSend(task, send.nonce, state.threadHistoryEpoch, reply)
                    assertNull("The old send must not come back as Resend (nonce=$nonce, reply=$reply)", settled.threadSends[task])
                    assertEquals(emptyList<Entry>(), threadTranscript(settled.threadEntries[thread].orEmpty()).queue(working = true))
                }
            }
            if (nonce != null) {
                val settled = state.finishingThreadSend(task, nonce, state.threadHistoryEpoch, ThreadSendOutcome.Sent(recalled))
                assertNull(settled.threadSends[task])
                assertEquals(listOf(recalled), settled.threadEntries[thread])
            }
        }
    }

    @Test fun `a recall requires current evidence for its own row and send`() {
        val thread = "thread-1"
        val task = "task-1"
        val send = PendingSend("n1", "b", "Original", 40, expectedThreadId = thread)
        val other = send.copy(nonce = "n2", text = "Another send")
        val queued = entry("saved", 40, "user", data = buildJsonObject { put("clientNonce", send.nonce) }).copy(rev = 125)
        val recalled = queued.copy(rev = 126, data = buildJsonObject {
            put("clientNonce", send.nonce); put("removed", true); put("recalled", 1710000000000L)
        })
        val state = AppState(Computer("fixture", "Studio", "fixture"), threadEntries = mapOf(thread to emptyList()))
            .holdingThreadSend(task, send).holdingThreadSend(task, other)
        val observed = state.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread, queued)))
        for (unrelated in listOf(
            recalled.copy(rev = queued.rev),
            recalled.copy(id = "other-row"),
            recalled.copy(botId = "other-thread"),
            recalled.copy(data = buildJsonObject {
                put("clientNonce", other.nonce); put("removed", true); put("recalled", 1710000000000L)
            }),
        )) {
            val current = observed.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(unrelated.botId, unrelated)))
            assertEquals(listOf(send, other), current.threadSends[task])
        }

        val history = state.receivingThreadHistory(thread, state.threadHistoryEpoch, listOf(queued))
        val unconfirmed = recalled.copy(data = JsonObject(recalled.data - "clientNonce"))
        val failed = send.copy(status = SendStatus.Failed)
        val restored = state.resetConversationHistory()
        val staleReply = restored.finishingThreadSend(task, send.nonce, state.threadHistoryEpoch, ThreadSendOutcome.Sent(recalled))
        assertEquals(listOf(failed, other), staleReply.threadSends[task])
        for (current in listOf(
            history.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread, unconfirmed))),
            history.receivingThreadHistory(thread, state.threadHistoryEpoch, listOf(recalled)),
            observed.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread,
                recalled.copy(data = buildJsonObject {
                    put("clientNonce", send.nonce); put("removed", true); put("recalled", "1710000000000")
                })))),
        )) {
            val settled = current.finishingThreadSend(task, send.nonce, state.threadHistoryEpoch, ThreadSendOutcome.Sent(queued))
            assertEquals(listOf(failed, other), settled.threadSends[task])
        }
    }

    @Test fun `an unsupported Edit releases a confirmed history send but keeps an invalidated reply retryable`() {
        val thread = "thread-1"
        val task = "task-1"
        val send = PendingSend("n1", "b", "Original", 40, expectedThreadId = thread,
            files = listOf(OutgoingFile("report-path", "report.bin", 3)))
        val queued = entry("saved", 40, "user", data = buildJsonObject {
            put("clientNonce", send.nonce); put("status", "queued")
        })
        val editing = AppState(Computer("fixture", "Studio", "fixture"), threadEntries = mapOf(thread to emptyList()))
            .holdingThreadSend(task, send)
            .receivingThreadHistory(thread, 0, listOf(queued))
            .protectingThreadEdit(send.nonce, queued)
        val replied = editing.finishingThreadSend(task, send.nonce, 0, ThreadSendOutcome.Sent(queued))
        assertEquals(ThreadSendEvidence.History, replied.threadSendEvidence[send.nonce])
        assertEquals(listOf(send), replied.threadSends[task])

        val released = replied.releasingUnsupportedThreadEdit(task, send.nonce, thread, current = true)
        assertNull(released.threadSends[task])
        assertEquals(listOf(queued), released.threadEntries[thread])
        assertNull(released.threadEdits[send.nonce])

        val removed = queued.copy(rev = queued.rev + 1, data = buildJsonObject { put("removed", true) })
        val tombstone = listOf(MirrorEvent.ThreadEntryChanged(thread, removed))
        val failed = send.copy(status = SendStatus.Failed)
        for ((state, current) in listOf(replied to false, replied.resetConversationHistory() to true,
            replied.receivingThreadEvents(tombstone) to true)) {
            val kept = state.releasingUnsupportedThreadEdit(task, send.nonce, thread, current)
            assertEquals(listOf(failed), kept.threadSends[task])
            assertNull(kept.threadEdits[send.nonce])
        }

        val stillInFlight = editing.releasingUnsupportedThreadEdit(task, send.nonce, thread, current = true)
        assertEquals(listOf(send), stillInFlight.threadSends[task])
        assertNull(stillInFlight.finishingThreadSend(task, send.nonce, 0, ThreadSendOutcome.Sent(queued)).threadSends[task])
    }

    @Test fun `a local Edit with a lost reply keeps the pending text and file`() {
        val thread = "thread-1"
        val task = "task-1"
        val send = PendingSend("n1", "b", "Original", 40, expectedThreadId = thread,
            files = listOf(OutgoingFile("report-path", "report.bin", 3)))
        val queued = entry("saved", 40, "user", data = buildJsonObject {
            put("clientNonce", send.nonce); put("status", "queued"); put("text", send.text)
        }).copy(rev = 125)
        val tombstone = MirrorEvent.ThreadEntryChanged(thread, queued.copy(rev = 126, data = buildJsonObject {
            put("status", "cancelled"); put("removed", true); put("recalled", 1710000000000L)
        }))
        val newer = ComposerDraft("draft", "Keep typing", listOf(OutgoingFile("notes-path", "notes.txt", 4)))
        val state = AppState(Computer("fixture", "Studio", "fixture"), threadEntries = mapOf(thread to emptyList()),
            drafts = mapOf(newer.botId to newer))
            .holdingThreadSend(task, send)
            .receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread, queued)))
        val nonce = requireNotNull(state.threadEditNonce(task, send.botId, queued))
        val withoutNonce = queued.copy(data = JsonObject(queued.data - "clientNonce"))
        assertEquals(nonce, state.threadEditNonce(task, send.botId, withoutNonce))
        assertNull(state.threadEditNonce(task, send.botId, withoutNonce.copy(id = "other-row")))
        assertNull(state.threadEditNonce(task, send.botId, withoutNonce.copy(rev = queued.rev - 1)))
        assertNull(state.threadEditNonce(task, send.botId, queued.copy(botId = "other-thread")))
        assertNull(state.threadEditNonce(task, "other-bot", queued))
        assertNull(state.threadEditNonce("other-task", send.botId, queued))
        val editing = state.protectingThreadEdit(nonce, queued).copy(busy = setOf(queuedKey(queued)))
        val sendReply = ThreadSendOutcome.Sent(queued)
        fun lostReply(from: AppState) = from.recoveringThreadEdit(task, nonce, "Lost reply").copy(busy = emptySet())
        for (tombstoneFirst in listOf(true, false)) {
            val after = if (tombstoneFirst) {
                lostReply(editing.receivingThreadEvents(listOf(tombstone)).finishingThreadSend(task, nonce, 0, sendReply))
            } else {
                lostReply(editing.finishingThreadSend(task, nonce, 0, sendReply)).receivingThreadEvents(listOf(tombstone))
            }
            val copy = after.threadSends[task]?.singleOrNull()
            assertEquals("Text after tombstoneFirst=$tombstoneFirst", send.text, copy?.text)
            assertEquals(send.files, copy?.files)
            assertEquals(SendStatus.Failed, copy?.status)
            assertEquals(ThreadSendEvidence.Removed(queued.id), after.threadSendEvidence[nonce])
            assertEquals(newer, after.drafts[newer.botId])
            assertNull(after.lastRecall)
            assertEquals(listOf(send.copy(nonce = "fresh")), after.forSettledRetry(task, nonce).threadSends[task])
        }
    }

    @Test fun `a successful reply cannot confirm a thread row removed at a higher revision`() {
        val thread = "thread-1"
        val task = "task-1"
        val send = PendingSend("n1", "b", "Original", 40, expectedThreadId = thread,
            files = listOf(OutgoingFile("report-path", "report.bin", 3)))
        val receipt = entry("saved", 40, "user", data = buildJsonObject { put("clientNonce", send.nonce) }).copy(rev = 125)
        val removed = receipt.copy(rev = 126, data = buildJsonObject { put("removed", true) })
        val state = AppState(Computer("fixture", "Studio", "fixture"), threadEntries = mapOf(thread to emptyList()))
            .holdingThreadSend(task, send)
        val observed = state.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread, receipt)))
        val unrelated = observed.receivingThreadEvents(listOf(
            MirrorEvent.ThreadEntryChanged(thread, removed.copy(rev = 124)),
            MirrorEvent.ThreadEntryChanged(thread, removed.copy(id = "another-row")),
            MirrorEvent.ThreadEntryChanged("another-thread", removed.copy(botId = "another-thread")),
            MirrorEvent.ThreadEntryChanged(thread, removed.copy(botId = "wrong-owner")),
        ))
        fun finish(current: AppState, reply: Entry = receipt) =
            current.finishingThreadSend(task, send.nonce, state.threadHistoryEpoch, ThreadSendOutcome.Sent(reply))

        assertEquals(emptyMap<String, List<PendingSend>>(), finish(unrelated).threadSends)
        val removal = listOf(MirrorEvent.ThreadEntryChanged(thread, removed))
        val revoked = observed.receivingThreadEvents(removal)
        for (current in listOf(revoked, revoked.copy(threadEntries = emptyMap()), state.receivingThreadEvents(removal))) {
            val failed = finish(current)
            assertEquals(listOf(send.copy(status = SendStatus.Failed)), failed.threadSends[task])
            assertEquals(current.threadEntries, failed.threadEntries)
            val retry = failed.forSettledRetry(task, send.nonce)
            assertEquals(listOf(send.copy(nonce = "fresh")), retry.threadSends[task])
            assertEquals(retry, retry.retryingThreadSend(task, send.nonce))
            assertEquals(retry, finish(retry, removed))
            assertEquals(retry, finish(retry, receipt))

            val staleReply = retry.finishingThreadSend(task, "fresh", state.threadHistoryEpoch, ThreadSendOutcome.Sent(receipt))
            val wrongOwner = retry.finishingThreadSend(task, "fresh", state.threadHistoryEpoch, ThreadSendOutcome.Sent(receipt.copy(botId = "thread-2",
                data = buildJsonObject { put("clientNonce", "fresh") })))
            assertEquals(staleReply, wrongOwner)
            assertEquals(current.threadEntries, staleReply.threadEntries)
            assertEquals(listOf(send.copy(nonce = "fresh", status = SendStatus.Failed)), staleReply.threadSends[task])
            val stillFresh = staleReply.retryingThreadSend(task, "fresh")
            assertEquals(retry, stillFresh)
            val newReceipt = receipt.copy(id = "new-row", rev = 127, data = buildJsonObject { put("clientNonce", "fresh") })
            val fresh = stillFresh.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread, newReceipt)))
                .finishingThreadSend(task, "fresh", state.threadHistoryEpoch, ThreadSendOutcome.Sent(receipt))
            assertEquals(emptyMap<String, List<PendingSend>>(), fresh.threadSends)
            assertEquals(emptyMap<String, Map<String, Long>>(), fresh.threadSendRemovals)
        }

        val freshLive = revoked.receivingThreadEvents(listOf(MirrorEvent.ThreadEntryChanged(thread, receipt.copy(rev = 127))))
        assertEquals(emptyMap<String, List<PendingSend>>(), finish(freshLive).threadSends)
        val restored = revoked.resetConversationHistory(100)
        assertEquals(emptyMap<String, Map<String, Long>>(), restored.threadSendRemovals)
        val retryAfterReset = finish(restored).retryingThreadSend(task, send.nonce)
        assertEquals(listOf(send), retryAfterReset.threadSends[task])
        assertEquals(emptyMap<String, List<PendingSend>>(),
            retryAfterReset.finishingThreadSend(task, send.nonce, restored.threadHistoryEpoch,
                ThreadSendOutcome.Sent(receipt.copy(rev = 99))).threadSends)
    }

    @Test fun `only a current matching removed reply makes resend use a fresh nonce`() {
        val task = "task-1"
        val send = PendingSend("original", "b", "Original", 40, expectedThreadId = "thread-1",
            files = listOf(OutgoingFile("report-path", "report.bin", 3)))
        val removed = entry("saved", 40, "user", data = buildJsonObject { put("clientNonce", send.nonce); put("removed", true) }).copy(rev = 125)
        val state = AppState(Computer("fixture", "Studio", "fixture")).holdingThreadSend(task, send)
        val reply = ThreadSendOutcome.Sent(removed)

        val failed = state.finishingThreadSend(task, send.nonce, state.threadHistoryEpoch, reply)
        assertEquals(listOf(send.copy(nonce = "fresh")), failed.forSettledRetry(task, send.nonce).threadSends[task])
        for (retry in listOf(
            failed.resetConversationHistory(),
            state.resetConversationHistory().finishingThreadSend(task, send.nonce, state.threadHistoryEpoch, reply),
            state.finishingThreadSend(task, send.nonce, state.threadHistoryEpoch, ThreadSendOutcome.Sent(removed.copy(botId = "other"))),
        )) {
            assertEquals(listOf(send), retry.retryingThreadSend(task, send.nonce).threadSends[task])
            assertNull(retry.threadSendEvidence[send.nonce])
        }
    }

    @Test fun `an offline removed retry keeps its nonce until catch-up validates the epoch`() {
        val task = "task-1"
        val thread = "thread-1"
        val send = PendingSend("original", "b", "Original", 40, expectedThreadId = thread,
            files = listOf(OutgoingFile("report-path", "report.bin", 3)))
        val original = entry("saved", 40, "user", data = buildJsonObject { put("clientNonce", send.nonce) }).copy(rev = 125)
        val removed = original.copy(rev = 126, data = buildJsonObject { put("clientNonce", send.nonce); put("removed", true) })
        val online = AppState(Computer("fixture", "Studio", "fixture"), loading = false, historyStream = UUID.randomUUID(),
            threadEntries = mapOf(thread to emptyList())).holdingThreadSend(task, send)
            .finishingThreadSend(task, send.nonce, 0, ThreadSendOutcome.Sent(removed))
        val oldSync = requireNotNull(online.threadRetrySync())
        val offline = online.copy(historyStream = null).retryingThreadSend(task, send.nonce)
        assertEquals(listOf(send), offline.threadSends[task])
        assertEquals(offline, offline.retryingThreadSend(task, send.nonce))
        assertEquals(offline, offline.preparingThreadRetry(task, send.nonce, oldSync, "fresh"))

        val newerStream = offline.copy(historyStream = UUID.randomUUID())
        assertEquals(newerStream, newerStream.preparingThreadRetry(task, send.nonce, oldSync, "fresh"))
        val sameEpoch = newerStream.preparingThreadRetry(task, send.nonce, requireNotNull(newerStream.threadRetrySync()), "fresh")
        assertEquals(listOf(send.copy(nonce = "fresh")), sameEpoch.threadSends[task])

        val restored = offline.resetConversationHistory(125)
        val caughtUp = restored.copy(historyStream = UUID.randomUUID(), historySnapshotEpoch = restored.threadHistoryEpoch)
        val reloaded = caughtUp.receivingThreadHistory(thread, caughtUp.threadHistoryEpoch, listOf(original))
        val retry = reloaded.preparingThreadRetry(task, send.nonce, requireNotNull(reloaded.threadRetrySync()), "fresh")
        assertEquals(listOf(send), retry.threadSends[task])
        assertNull(retry.finishingThreadSend(task, send.nonce, restored.threadHistoryEpoch, ThreadSendOutcome.Sent(original)).threadSends[task])
    }

    @Test fun `a chat already at its start can page past the restored catch-up`() = runBlocking {
        val bot = "b"
        val state = AppState(Computer("fixture", "Studio", "fixture"), selectedBot = bot,
            historyEnd = mapOf(bot to HistoryEnd.Complete, "other" to HistoryEnd.MemoryFull))
        assertEquals(state, state.resetConversationHistory(500))

        val backup = (1L..250L).map { entry("backup-$it", it, "user", bot) }
        val restored = state.resetConversationHistory().copy(entries = backup.takeLast(200))
        assertEquals(state.threadHistoryEpoch + 1, restored.threadHistoryEpoch)
        var entries = restored.entries
        val requests = mutableListOf<Long>()
        pageUntil(found = { entries.first().seq == 1L },
            more = { Residency.needsEarlier(entries.size, bot in restored.historyEnd) }) {
            val before = entries.first().seq
            requests.add(before)
            entries = backup.filter { it.seq < before }.takeLast(100) + entries
        }
        assertEquals(listOf(51L), requests)
        assertEquals(backup.first().id, entries.first().id)
        assertEquals(emptyMap<String, HistoryEnd>(), restored.historyEnd)
    }

    @Test fun `a thread's chat is what it was told, its messages and what it put in the chat, without its steps`() {
        val told = entry("told", 10, "user", data = buildJsonObject { put("text", "Fix login"); put("from", "host") })
        val tool = entry("tool", 20, "tool")
        val thought = entry("thought", 21, "thought", data = buildJsonObject { put("text", "Hmm") })
        val reply = entry("reply", 30, "agent", data = buildJsonObject { put("text", "Done"); put("final", true) })
        val mine = entry("mine", 40, "user", data = buildJsonObject { put("text", "Also the tests"); put("status", "queued"); put("clientNonce", "n1") })
        val card = entry("card", 25, "permission", botId = "b", data = buildJsonObject {
            put("status", "pending"); putJsonObject("thread") { put("id", "thread-1") }
        })
        val chatOnly = entry("chat", 26, "agent", botId = "b", data = buildJsonObject { put("text", "Hi"); put("final", true) })
        val sends = listOf(PendingSend("n1", "b", "Also the tests", 40), PendingSend("n2", "b", "Later", 50))
        val entries = listOf(told, tool, thought, reply, mine)
        // While it works, the user's waiting message sits over the composer; its send already arrived as that message.
        assertEquals(listOf("told", "card", "reply", "n2"), rows(threadChatItems(entries, listOf(card, chatOnly), "thread-1", sends, live = true)))
        assertEquals(listOf("told", "card", "reply", "mine", "n2"), rows(threadChatItems(entries, listOf(card, chatOnly), "thread-1", sends, live = false)))
        // A task no thread has taken has nothing of the chat's.
        assertEquals(listOf("told", "reply", "mine"), rows(threadChatItems(entries, listOf(card), null, emptyList(), live = false)))
    }
}
