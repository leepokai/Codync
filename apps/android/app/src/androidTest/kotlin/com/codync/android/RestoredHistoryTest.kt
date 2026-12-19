package com.codync.android

import android.app.Application
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.Artifact
import com.codync.android.core.ArtifactCard
import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.Entry
import com.codync.android.core.HostError
import com.codync.android.core.HostRoute
import com.codync.android.core.LibraryItem
import com.codync.android.core.LinkState
import com.codync.android.core.MirrorEvent
import com.codync.android.core.OutgoingFile
import com.codync.android.core.PendingSend
import com.codync.android.core.ReplyQuote
import com.codync.android.core.SendStatus
import com.codync.android.core.TaskCard
import com.codync.android.core.ThreadSendOutcome
import com.codync.android.core.WireJson
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import com.codync.android.core.queue
import com.codync.android.core.threadDraftKey
import com.codync.android.core.threadTranscript
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class RestoredHistoryTest {
    @Test fun sharingAMovedEditReadsTheOriginalUploadAndRejectsAnInvalidatedScope() {
        for (parked in listOf(false, true)) withStore(query = { page() }, head = 310, chatOpen = false) {
            val original = ThreadDraftTarget(id, "same-host", BOT, "task", "original-thread")
            val replacement = WorkTask(original.taskId, "Task", WorkStatus.Working, thread = "replacement", talk = true)
            val file = OutgoingFile("", "report.bin", 3, upload = UUID.randomUUID().toString())
            val recall = ThreadDraftRecall(original, "entry", 4)
            val draft = if (parked) Recalled("Keep this edit", listOf(file), null, emptyList(), null).asParkedThreadRecall(recall)
            else ComposerDraft(original.draftKey, "Keep this edit", files = listOf(file), threadRecalls = listOf(recall)).asThreadAttempt(40)
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 309, work = listOf(replacement)))))

            withHistoryStream(310, 0) {
                state.first { it.historyStream != null }
                mutableState.update { it.copy(drafts = mapOf(draft.botId to draft)).restoringThreadAttempts() }
                val scope = requireNotNull(state.value.movedThreadEditScope(BOT, replacement.id, requireNotNull(replacement.thread)))
                var loseLinkAfterRead = false
                var current = true
                val link = ThreadDraftLink(scope.sync, { current }) { method, _, body ->
                    assertEquals("readUpload", method)
                    val request = body().jsonObject
                    assertEquals(original.threadId, request.text("botId"))
                    assertNull(request["taskId"])
                    assertEquals(file.upload, request.text("uploadId"))
                    if (loseLinkAfterRead) current = false
                    buildJsonObject { put("size", 3); put("data", "YWJj") }
                }
                var shared: File? = null
                try {
                    shareMovedThreadEditFile(scope, draft.nonce, file.key, { link }) { shared = it }
                    assertEquals(file.name, shared?.name)
                    assertEquals("abc", withContext(Dispatchers.IO) { shared?.readText() })
                } finally {
                    withContext(Dispatchers.IO) { shared?.parentFile?.deleteRecursively() }
                }
                loseLinkAfterRead = true
                val denied = runCatching {
                    shareMovedThreadEditFile(scope, draft.nonce, file.key, { link }) { error("Stale export opened the share sheet") }
                }
                assertTrue(denied.exceptionOrNull() is kotlinx.coroutines.CancellationException)
                assertEquals(listOf(draft), state.value.movedThreadEdits(scope))
            }
        }
    }

    @Test fun sharingTheMatchingCardUsesRetainedHtmlAfterTheEventStreamDrops() = withStore(query = { page() }) {
        val content = "<p>Offline report</p>"
        val report = Artifact("report", BOT, "Offline report", size = content.length.toLong(), sha256 = "cached", updatedAt = 20, rev = 20)
        val target = artifactCardAfterDrop(report, content, ArtifactCard(report.id, report.title, report.updatedAt))
        val reports = mutableListOf<AnalyticsEvent>()
        val key = state.value.artifactScope().actionKey("share-artifact:${report.id}")
        var shared: File? = null
        assertTrue(shareArtifact(BOT, target, { reports += it }) { shared = it })
        actions[key]?.join()
        val file = requireNotNull(shared)
        try {
            assertEquals("Offline report.html", file.name)
            assertEquals(content, withContext(Dispatchers.IO) { file.readText() })
            assertEquals(listOf(AnalyticsEvent.ArtifactOfflineExportUsed), reports)
        } finally {
            withContext(Dispatchers.IO) { file.parentFile?.deleteRecursively() }
        }
        var failed: File? = null
        try {
            assertTrue(shareArtifact(BOT, target, { reports += it }) { failed = it; throw IOException("No share sheet") })
            actions[key]?.join()
            assertEquals("No share sheet", state.value.error)
            assertEquals(listOf(AnalyticsEvent.ArtifactOfflineExportUsed), reports)
        } finally {
            withContext(Dispatchers.IO) { failed?.parentFile?.deleteRecursively() }
        }
    }

    @Test fun sharingANewerCardDoesNotExportTheEarlierHtmlOffline() = withStore(query = { page() }) {
        val content = "<p>Earlier report</p>"
        val report = Artifact("report", BOT, "Earlier report", size = content.length.toLong(), sha256 = "cached", updatedAt = 20, rev = 20)
        val target = artifactCardAfterDrop(report, content, ArtifactCard(report.id, "Newer report", 21))
        var shared: File? = null
        val reports = mutableListOf<AnalyticsEvent>()
        try {
            assertEquals(report, state.value.artifacts.details[report.id])
            assertEquals(content, state.value.artifacts.html[report.id]?.text)
            assertTrue(shareArtifact(BOT, target, { reports += it }) { shared = it })
            actions[state.value.artifactScope().actionKey("share-artifact:${report.id}")]?.join()
            assertNull(shared)
            assertTrue(reports.isEmpty())
            assertEquals("Connect to this computer to open the artifact", state.value.error)
        } finally {
            withContext(Dispatchers.IO) { shared?.parentFile?.deleteRecursively() }
        }
    }

    private suspend fun AppStore.artifactCardAfterDrop(report: Artifact, html: String, card: ArtifactCard): OpenArtifact {
        val target = withHistoryStream(head = 300, count = 0) { events ->
            state.first { it.historyStream != null }
            mutableState.update { it.copy(artifacts = it.artifacts.store(report, html, it.connectionEpoch)) }
            val entry = row(301).copy(kind = "agent", data = buildJsonObject {
                put("final", true)
                put("artifact", WireJson.encodeToJsonElement(card))
            })
            events.send(buildJsonObject { put("type", "entry"); put("entry", WireJson.encodeToJsonElement(entry)) })
            val mirrored = state.first { it.entries.any { row -> row.id == entry.id } }
            val shown = mirrored.entries.first { it.id == entry.id }
            OpenArtifact(shown.botId, requireNotNull(shown.artifact), shown.id, mirrored.artifactEpoch)
        }
        assertNull(state.value.historyStream)
        return target
    }

    @Test fun aLibraryReadRefreshesCardsAfterReconnectWithoutRewinding() = withStore(query = { page() }) {
        val reports = mutableListOf<AnalyticsEvent>()
        val discarded = Artifact("a", BOT, "Discarded rename", size = 0, updatedAt = 30, rev = 310)
        val restored = discarded.copy(title = "Restored title", updatedAt = 20, rev = 220)
        val card = ArtifactCard(discarded.id, discarded.title, discarded.updatedAt)
        suspend fun reconnect() {
            val connection = withContext(Dispatchers.IO) { requireNotNull(database).beginIconConnection() }
            mutableState.update { it.copy(connectionEpoch = connection) }
        }
        fun read(row: Artifact, scope: ArtifactScope = state.value.artifactScope()) {
            val response = buildJsonObject {
                put("items", buildJsonArray {
                    add(buildJsonObject { put("kind", "artifact"); put("at", row.updatedAt); put("artifact", WireJson.encodeToJsonElement(row)) })
                })
            }
            receiveLibrary(BOT, scope, response) { reports += it }
        }
        fun assertTitles(title: String) {
            val current = state.value
            val row = current.artifacts.library(BOT, current.library.getValue(BOT)).single() as LibraryItem.ArtifactItem
            assertEquals(title, row.artifact.title)
            assertEquals(title, current.artifacts.title(card))
        }

        reconnect()
        val old = state.value.artifactScope()
        read(discarded)
        mutableState.update { it.copy(artifacts = it.artifacts.store(discarded, "Old HTML", old.connection)) }
        assertTitles(discarded.title)

        reconnect()
        withHistoryStream(head = 350, count = 1, onSubscribe = { since -> assertEquals(300L, since) }) { events ->
            events.send(buildJsonObject {
                put("type", "bot"); put("bot", WireJson.encodeToJsonElement(Bot("other", "Other bot", rev = 350)))
            })
            val caughtUp = state.first { it.historyStream != null }
            assertEquals(old.epoch, state.value.artifactEpoch)
            assertEquals(350L, caughtUp.mirrorRevision)
            read(restored)
            read(restored)
            read(discarded, old)
            assertTitles(restored.title)
            assertNull(state.value.artifacts.html[card.id])
            assertEquals(20L, state.value.artifacts.newest(card.id, card.updatedAt))

            val current = restored.copy(title = "Current rename", rev = 351)
            events.send(buildJsonObject { put("type", "artifact"); put("rev", current.rev); put("artifact", WireJson.encodeToJsonElement(current)) })
            state.first { it.artifacts.details[card.id] == current }
            read(restored.copy(updatedAt = 40))
            read(restored.copy(rev = 0))
            assertTitles(current.title)
            assertEquals(listOf(AnalyticsEvent.LibraryTitleRevisionRegressed), reports)
            assertEquals(350L, state.value.mirrorRevision)
        }
        val beforeRestore = state.value.artifactScope()
        assertTrue(applyMirrorBatch(listOf(hello(200))))
        read(discarded, beforeRestore)
        assertTrue(state.value.artifacts.details.isEmpty())
        assertTrue(state.value.library.isEmpty())
    }

    @Test fun aThreadPageKeepsTheRetryFileUntilLiveDeliveryEvenAcrossAClosedThreadAndRestore() = withStore(query = { page() }) {
        val thread = "thread-1"
        val task = "task-1"
        val bytes = byteArrayOf(1, 2, 3)
        val file = withContext(Dispatchers.IO) {
            File(AttachmentFiles.outgoingFolder(local.directory), "report").apply { writeBytes(bytes) }
        }
        val send = PendingSend("original", BOT, "Original", 40, status = SendStatus.Failed, expectedThreadId = thread,
            files = listOf(OutgoingFile(file.path, "report.bin", bytes.size.toLong())))
        val receipt = row(40, rev = 380).copy(botId = thread, data = buildJsonObject { put("clientNonce", send.nonce) })
        val reports = mutableListOf<AnalyticsEvent>()
        watchThread(thread)
        mutableState.update { it.copy(threadEntries = mapOf(thread to emptyList())).holdingThreadSend(task, send) }
        val epoch = state.value.threadHistoryEpoch

        receiveThreadHistory(thread, epoch, listOf(receipt))
        assertEquals(listOf(receipt), state.value.threadEntries[thread])
        assertEquals(listOf(send), state.value.threadSends[task])
        closeThread(thread)
        assertNull(state.value.threadEntries[thread])
        assertFalse(applyMirrorBatch(listOf(hello(350))) { reports += it })
        assertEquals(epoch + 1, state.value.threadHistoryEpoch)
        assertEquals(listOf(AnalyticsEvent.ThreadSendHistoryObservationReset), reports)
        val retry = state.value.threadSends.getValue(task).single()
        assertEquals(send, retry)
        assertEquals(thread, retry.body(taskId = task)["expectedThreadId"]?.jsonPrimitive?.contentOrNull)
        assertArrayEquals(bytes, withContext(Dispatchers.IO) { file.readBytes() })

        val other = receipt.copy(botId = "other-thread")
        receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(other.botId, other)))
        assertEquals(listOf(retry), state.value.threadSends[task])
        receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(thread, receipt.copy(rev = 351))))
        assertNull(state.value.threadSends[task])
        // sleep-ok: poll for attachment cleanup within the fixture timeout.
        withContext(Dispatchers.IO) { while (file.exists()) delay(10) }
    }

    @Test fun anEditedQueuedSendReleasesOnlyItsRetryFile() = withStore(query = { page() }) {
        val thread = "thread-1"
        val task = "task-1"
        val key = threadDraftKey(BOT, task)
        val (sent, editing) = withContext(Dispatchers.IO) {
            val folder = AttachmentFiles.outgoingFolder(local.directory)
            File(folder, "sent").apply { writeText("sent") } to File(folder, "editing").apply { writeText("editing") }
        }
        watchThread(thread)
        mutableState.update { it.copy(threadEntries = mapOf(thread to emptyList())) }
        updateDraft(ComposerDraft(key, "Original", listOf(OutgoingFile(sent.path, "report.bin", 4))))
        sendToThread(BOT, task, thread, key, "Original")
        val send = state.value.threadSends.getValue(task).single()
        val queued = row(301).copy(botId = thread, data = buildJsonObject {
            put("clientNonce", send.nonce); put("status", "queued"); put("text", send.text)
        })
        receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(thread, queued)))
        assertEquals(listOf(queued), state.value.threadEntries[thread])
        assertEquals(listOf(send), state.value.threadSends[task])

        // Model the composer after a successful Edit, with the recalled upload and a new local file.
        val draft = ComposerDraft(key, "Original\n\nKeep typing", listOf(
            OutgoingFile("", "report.bin", 4, upload = UUID.randomUUID().toString()),
            OutgoingFile(editing.path, "notes.txt", 7),
        ))
        updateDraft(draft)
        val tombstone = queued.copy(rev = 302, data = buildJsonObject {
            put("status", "cancelled"); put("removed", true); put("recalled", 1710000000000L)
        })
        receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(thread, tombstone)))
        assertNull(state.value.threadSends[task])
        assertEquals(draft, state.value.drafts[key])
        draftWriter?.join()
        withContext(Dispatchers.IO) {
            assertEquals(listOf(draft), requireNotNull(draftBook).read())
            // sleep-ok: poll for attachment cleanup within the fixture timeout.
            while (sent.exists()) delay(10)
            assertEquals("editing", editing.readText())
        }
    }

    private enum class RecallReconnect { SameHost, Restored, Replaced }

    @Test fun aConfirmedQueuedSendKeepsItsRecalledDraftOnlyOnTheSameMirror() {
        for (reconnect in RecallReconnect.entries) withStore(query = { page() }, chatOpen = false) {
            coroutineScope {
                val thread = "thread-1"
                val task = WorkTask("task-1", "Fix login", WorkStatus.Working, thread = thread, talk = true)
                val key = threadDraftKey(BOT, task.id)
                val send = PendingSend("confirmed", BOT, "Original", 40, status = SendStatus.Sending, expectedThreadId = thread)
                val upload = UUID.randomUUID().toString()
                val queueData = WireJson.parseToJsonElement(
                    """{"text":"Original","status":"queued","clientNonce":"confirmed","attachments":[{"id":"$upload","name":"report.bin","size":3}]}""",
                ) as JsonObject
                val queued = row(301).copy(botId = thread, data = queueData)
                val removed = queued.copy(rev = 302, data = buildJsonObject {
                    put("status", "cancelled"); put("removed", true); put("recalled", 1710000000000L)
                })
                val localFile = withContext(Dispatchers.IO) {
                    File(AttachmentFiles.outgoingFolder(local.directory), "notes").apply { writeText("notes") }
                }
                val draftFile = OutgoingFile(localFile.path, "notes.txt", 5)
                val draft = ComposerDraft(key, "Keep typing", listOf(draftFile))
                val asked = CompletableDeferred<Unit>()
                val reply = CompletableDeferred<Recalled>()
                val result = CompletableDeferred<Result<Unit>>()
                val editScope = this
                applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 301, work = listOf(task)))))
                watchThread(thread)
                mutableState.update { it.copy(threadEntries = mapOf(thread to emptyList())).holdingThreadSend(task.id, send) }
                val epoch = state.value.threadHistoryEpoch

                withHistoryStream(301, 0) {
                    state.first { it.historyStream != null }
                    updateThreadReceipts { it.finishingThreadSend(task.id, send.nonce, epoch, ThreadSendOutcome.Sent(queued)) }
                    assertNull(state.value.threadSends[task.id])
                    assertEquals(listOf(queued), state.value.threadEntries[thread])
                    editScope.launch {
                        result.complete(runCatching {
                            recallThreadQueued(queued, key, BOT, task.id) { _, checkTarget ->
                                checkTarget(state.value)
                                asked.complete(Unit)
                                reply.await()
                            }
                        })
                    }
                    asked.await()
                    updateDraft(draft)
                }
                assertNull(state.value.historyStream)

                val head = if (reconnect == RecallReconnect.Restored) 300L else 302L
                val host = if (reconnect == RecallReconnect.Replaced) "new-host" else "same-host"
                val allowHello = CompletableDeferred<Unit>()
                withHistoryStream(head, 1, onSubscribe = { allowHello.await() }, hostId = host) { events ->
                    reply.complete(recalled(queueData))
                    yield()
                    assertFalse(result.isCompleted)
                    assertEquals(draft, state.value.drafts[key])
                    assertNull(state.value.lastRecall)
                    allowHello.complete(Unit)
                    events.send(buildJsonObject {
                        put("type", "threadEntry"); put("thread", thread); put("entry", WireJson.encodeToJsonElement(removed))
                    })
                    val completed = result.await()
                    if (reconnect == RecallReconnect.SameHost) {
                        completed.getOrThrow()
                        val draftAfter = state.value.drafts.getValue(key)
                        assertEquals(epoch, state.value.threadHistoryEpoch)
                        assertEquals(key, state.value.lastRecall?.draftKey)
                        assertEquals("Original\n\nKeep typing", draftAfter.text)
                        assertEquals(listOf(OutgoingFile("", "report.bin", 3, upload = upload), draftFile), draftAfter.files)
                        assertEquals(listOf(removed), state.value.threadEntries[thread])
                    } else {
                        assertTrue(completed.exceptionOrNull() is IOException)
                        assertTrue(state.value.threadHistoryEpoch > epoch)
                        assertEquals(draft, state.value.drafts[key])
                        assertNull(state.value.lastRecall)
                    }
                }
            }
        }
    }

    @Test fun aFullDraftBookRefusesThreadEditBeforeChangingTheHostQueue() = withStore(query = { page() }, head = 310, chatOpen = false) {
        val thread = "thread-1"
        val task = WorkTask("task-1", "Fix login", WorkStatus.Working, thread = thread, talk = true)
        val key = threadDraftKey(BOT, task.id)
        val original = row(31, rev = 309).copy(botId = thread, data = body("status" to "queued", "text" to "Original"))
        val drafts = otherDrafts(63) + ComposerDraft(key, "Keep typing")
        drafts.forEach { updateDraft(it) }
        draftWriter?.join()
        applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 308, work = listOf(task)))))
        watchThread(thread)
        mutableState.update { it.copy(threadEntries = mapOf(thread to emptyList())) }

        withHistoryStream(310, 0) {
            val sync = requireNotNull(state.first { it.threadRetrySync() != null }.threadRetrySync())
            receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(thread, original)))
            var writes = 0
            val link = ThreadDraftLink(sync, { true }) { _, _, payload ->
                payload()
                writes++
                buildJsonObject { put("text", "Original"); put("attachments", JsonArray(emptyList())) }
            }
            assertTrue(recallQueued(original, key, BOT, task.id, acceptedLink = { link }))
            actions[queuedKey(original)]?.join()
            assertEquals(0, writes)
            assertEquals("Too many drafts. Send or clear an older draft first.", state.value.error)
            assertEquals(listOf(original), state.value.threadEntries[thread])
            assertNull(state.value.lastRecall)
            assertEquals(drafts.associateBy { it.botId }, state.value.drafts)
            assertEquals(drafts.toSet(), withContext(Dispatchers.IO) { requireNotNull(draftBook).read().toSet() })
        }
    }

    private enum class MovedEditReply { OtherClient, LocalSend, AwaitingReplacement, Refused, Malformed, Cancelled, Restored, Replaced }

    @Test fun aMovedQueuedEditKeepsOnlyConfirmedRepliesOutsideTheComposer() {
        for (mode in MovedEditReply.entries) withStore(query = { page() }, head = 310, chatOpen = false) {
            val thread = "thread-1"
            val task = WorkTask("task-1", "Fix login", WorkStatus.Working, thread = thread, talk = true)
            val replacement = task.copy(thread = "replacement", talk = false)
            val key = threadDraftKey(BOT, task.id)
            val text = "  Original text\n\n🙂\n "
            val upload = OutgoingFile("", "report.bin", 3, upload = "original-upload")
            val quote = ReplyQuote(id = "quoted-row", author = BOT, text = "The selected excerpt", part = true)
            val receipt = buildJsonObject {
                put("replyTo", WireJson.encodeToJsonElement(quote))
                put("text", text)
                put("attachments", buildJsonArray {
                    add(buildJsonObject { put("id", upload.upload); put("name", upload.name); put("size", upload.size) })
                })
                put("pasted", buildJsonArray { add(JsonPrimitive("Original")) })
            }
            val rowData = JsonObject(receipt + ("status" to JsonPrimitive("queued")) + ("clientNonce" to JsonPrimitive("sender")))
            val original = row(31, rev = 309).copy(botId = thread, data = rowData)
            val localFile = withContext(Dispatchers.IO) {
                File(AttachmentFiles.outgoingFolder(local.directory), "notes").apply { writeText("notes") }
            }
            val newDraft = ComposerDraft(key, "Keep typing", listOf(OutgoingFile(localFile.path, "notes.txt", 5)))
            val fillers = otherDrafts(62)
            fillers.forEach { updateDraft(it) }
            updateDraft(newDraft)
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 308, work = listOf(task)))))
            watchThread(thread)
            mutableState.update { it.copy(threadEntries = mapOf(thread to emptyList())) }
            withHistoryStream(310, 0) { events ->
                state.first { it.threadRetrySync() != null }
                if (mode == MovedEditReply.LocalSend) {
                    val send = PendingSend("sender", BOT, text, 40, expectedThreadId = thread)
                    mutableState.update { it.holdingThreadSend(task.id, send) }
                }
                receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(thread, original)))
                val asked = CompletableDeferred<Unit>()
                val back = CompletableDeferred<JsonObject>()
                val calls = mutableListOf<String>()
                val link = ThreadDraftLink(requireNotNull(state.value.threadRetrySync()), { true }) { method, _, payload ->
                    calls += method
                    val request = payload().jsonObject
                    assertEquals(BOT, request.text("botId"))
                    assertEquals(task.id, request.text("taskId"))
                    assertEquals(thread, request.text("expectedThreadId"))
                    assertEquals(original.id, request.text("entryId"))
                    asked.complete(Unit)
                    back.await()
                }
                assertTrue(recallQueued(original, key, BOT, task.id, acceptedLink = { link }))
                val action = requireNotNull(actions[queuedKey(original)])
                asked.await()
                val competingKey = "competing-draft"
                editDraft(competingKey, "An ordinary new draft")
                assertNull(state.value.drafts[competingKey])
                editDraft(key, "Keep typing during Edit")
                val keptDraft = newDraft.copy(text = "Keep typing during Edit")
                assertEquals(keptDraft, state.value.drafts[key])
                if (mode == MovedEditReply.LocalSend) {
                    val competingEntry = original.copy(id = "second-queued", seq = 32, data = JsonObject(original.data - "clientNonce"))
                    receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(thread, competingEntry)))
                    assertTrue(recallQueued(competingEntry, key, BOT, task.id, acceptedLink = { link }))
                    actions[queuedKey(competingEntry)]?.join()
                    assertEquals("Too many drafts. Send or clear an older draft first.", state.value.error)
                    assertEquals(listOf("recallQueuedForEdit"), calls)
                    assertTrue(state.value.threadEdits.containsKey("sender"))
                }
                clearError()
                val removed = original.copy(rev = 311, data = buildJsonObject {
                    put("status", "cancelled"); put("removed", true); put("recalled", 1710000000000L)
                })
                receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(thread, removed)))
                if (mode == MovedEditReply.AwaitingReplacement) {
                    events.send(buildJsonObject {
                        put("type", "bot")
                        put("bot", WireJson.encodeToJsonElement(Bot(BOT, "Bot", rev = 312)))
                    })
                    state.first { it.threadDraftTask(BOT, task.id) == null }
                } else {
                    events.send(workEvent(replacement, 312))
                    state.first { it.threadDraftTask(BOT, task.id)?.thread == replacement.thread }
                }
                closeThread(thread)
                if (mode == MovedEditReply.LocalSend) assertEquals("sender", state.value.threadSends[task.id]?.single()?.nonce)
                if (mode == MovedEditReply.Restored) resetThreadHistoryIfNeeded()
                if (mode == MovedEditReply.Replaced) mutableState.update { it.copy(historyHostId = "new-host") }
                if (mode == MovedEditReply.Cancelled) action.cancelAndJoin() else back.complete(when (mode) {
                    MovedEditReply.Refused -> JsonObject(receipt + ("refused" to JsonPrimitive("sent")))
                    MovedEditReply.Malformed -> JsonObject(receipt + ("attachments" to JsonArray(listOf(JsonObject(emptyMap())))))
                    else -> receipt
                })
                action.join()
                assertEquals(listOf("recallQueuedForEdit"), calls)
                assertEquals(keptDraft, state.value.drafts[key])
                assertNull(state.value.lastRecall)
                assertNull(state.value.threadSends[task.id])
                val kept = mode in setOf(MovedEditReply.OtherClient, MovedEditReply.LocalSend, MovedEditReply.AwaitingReplacement)
                if (mode == MovedEditReply.AwaitingReplacement) {
                    events.send(workEvent(replacement, 313))
                    state.first { it.threadDraftTask(BOT, task.id)?.thread == replacement.thread }
                }
                draftWriter?.join()
                val saved = withContext(Dispatchers.IO) { requireNotNull(draftBook).recover(emptySet()) }
                val originalDrafts = (fillers + keptDraft).associateBy { it.botId }
                assertEquals(originalDrafts, saved.associateBy { it.botId }.filterKeys { it in originalDrafts })
                if (kept) {
                    val scope = requireNotNull(state.value.movedThreadEditScope(BOT, task.id, requireNotNull(replacement.thread)))
                    val restored = state.value.copy(drafts = saved.associateBy { it.botId }).restoringThreadAttempts()
                    val parked = restored.movedThreadEdits(scope).single()
                    assertEquals(parked.nonce, state.value.movedThreadEdits(scope).single().nonce)
                    assertEquals(64, saved.size)
                    assertEquals(keptDraft, restored.drafts[key])
                    assertEquals(text, parked.text)
                    assertEquals(listOf(upload), parked.files)
                    assertEquals(listOf("Original"), parked.pasted)
                    val target = ThreadDraftTarget(id, "same-host", BOT, task.id, thread)
                    assertEquals(ThreadDraftRecall(target, original.id, original.seq, replyTo = quote), parked.threadRecalls.single())
                    assertNull(restored.threadSends[task.id])
                    assertNull(state.value.error)
                } else {
                    assertEquals(63, saved.size)
                    if (mode != MovedEditReply.Cancelled) assertTrue(state.value.error != null)
                    editDraft(competingKey, "An ordinary new draft")
                    draftWriter?.join()
                    assertEquals(64, withContext(Dispatchers.IO) { requireNotNull(draftBook).read().size })
                }
            }
        }
    }

    private fun otherDrafts(count: Int) = List(count) { ComposerDraft("other-$it", "Other draft $it") }

    private enum class FreshEdit { Supported, OlderHost, ChangedRow, ChangedComposer, ChangedBook, FilledAfterWrite, UploadRefused, SendRefused }

    @Test fun aFreshQueuedEditUsesOnlyGuardedWrites() {
        for (mode in FreshEdit.entries) withStore(query = { page() }, head = 310, chatOpen = false) {
            val thread = "thread-1"
            val task = WorkTask("task-1", "Fix login", WorkStatus.Working, thread = thread, talk = true)
            val key = threadDraftKey(BOT, task.id)
            val data = WireJson.parseToJsonElement(
                """{"text":"Original","status":"queued","clientNonce":"original","attachments":[{"id":"original-upload","name":"report.bin","size":3}]}""",
            ).jsonObject
            val original = row(31, rev = 309).copy(botId = thread, data = data)
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 308, work = listOf(task)))))
            watchThread(thread)
            mutableState.update { it.copy(threadEntries = mapOf(thread to emptyList())) }
            val localFile = withContext(Dispatchers.IO) {
                File(AttachmentFiles.outgoingFolder(local.directory), "notes").apply { writeText("notes") }
            }
            val draft = ComposerDraft(key, "Keep typing", listOf(OutgoingFile(localFile.path, "notes.txt", 5)))
            val lastSlot = mode in setOf(FreshEdit.Supported, FreshEdit.ChangedComposer, FreshEdit.ChangedBook, FreshEdit.FilledAfterWrite)
            if (lastSlot) otherDrafts(62).forEach { updateDraft(it) }
            updateDraft(draft)
            draftWriter?.join()
            val fullComposer = draft.copy(files = draft.files + List(19) { OutgoingFile("", "extra-$it", 1, upload = "extra-$it") })
            val calls = mutableListOf<String>()
            withHistoryStream(310, 0) {
                state.first { it.threadRetrySync() != null }
                if (mode == FreshEdit.OlderHost) {
                    val pending = PendingSend("original", BOT, "Original", 40, status = SendStatus.Sending, expectedThreadId = thread)
                    mutableState.update { it.holdingThreadSend(task.id, pending) }
                }
                receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(thread, original)))
                val link = ThreadDraftLink(requireNotNull(state.value.threadRetrySync()), { true }) { method, _, payload ->
                    if (method == "recallQueuedForEdit") when (mode) {
                        FreshEdit.ChangedRow -> receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(thread, original.copy(rev = 310))))
                        FreshEdit.ChangedComposer -> addDraftFiles(key, fullComposer.files.drop(draft.files.size))
                        FreshEdit.ChangedBook -> draftBook = DraftBook(local.directory, id)
                        else -> Unit
                    }
                    val request = payload().jsonObject
                    calls += method
                    assertEquals(BOT, request.text("botId"))
                    assertEquals(task.id, request.text("taskId"))
                    assertEquals(thread, request.text("expectedThreadId"))
                    when (method) {
                        "recallQueuedForEdit" -> {
                            assertEquals(original.id, request.text("entryId"))
                            assertEquals("true", request.text("draftMerged"))
                            if (mode == FreshEdit.OlderHost) throw HostError(404, "unknown method")
                            if (mode == FreshEdit.FilledAfterWrite) addDraftFiles(key, fullComposer.files.drop(draft.files.size))
                            JsonObject(original.data - "status")
                        }
                        "uploadToExpectedThread" -> {
                            assertEquals("notes.txt", request.text("name"))
                            if (mode == FreshEdit.UploadRefused) throw HostError(404, "unknown method")
                            JsonObject(emptyMap())
                        }
                        "sendToExpectedThread" -> {
                            assertEquals("Original\n\nKeep typing", request.text("text"))
                            val uploads = request.getValue("attachments") as JsonArray
                            assertEquals(2, uploads.size)
                            assertEquals("original-upload", uploads[0].jsonPrimitive.content)
                            if (mode == FreshEdit.SendRefused) throw HostError(404, "unknown method")
                            sentThreadEntry(original, requireNotNull(request.text("clientNonce")))
                        }
                        else -> error("Unexpected call: $method")
                    }
                }
                recallQueued(original, key, BOT, task.id, acceptedLink = { link })
                actions[queuedKey(original)]?.join()
                if (mode in setOf(FreshEdit.ChangedRow, FreshEdit.ChangedComposer, FreshEdit.ChangedBook)) {
                    assertTrue(calls.isEmpty())
                    assertEquals(if (mode == FreshEdit.ChangedComposer) fullComposer else draft, state.value.drafts[key])
                    assertNull(state.value.lastRecall)
                    if (lastSlot) {
                        editDraft("another", "The slot is available again")
                        assertEquals(64, state.value.drafts.size)
                    }
                    return@withHistoryStream
                }
                assertEquals(listOf("recallQueuedForEdit"), calls)
                if (mode == FreshEdit.FilledAfterWrite) {
                    val scope = requireNotNull(state.value.movedThreadEditScope(BOT, task.id, thread))
                    val parked = state.value.movedThreadEdits(scope).single()
                    assertEquals(parked, savedDrafts[parked.botId])
                    assertEquals("Original", parked.text)
                    assertEquals(listOf("original-upload"), parked.files.map { it.upload })
                    assertEquals(fullComposer, state.value.drafts[key])
                    assertEquals(64, state.value.drafts.size)
                    assertNull(state.value.lastRecall)
                } else if (mode == FreshEdit.OlderHost) {
                    assertEquals(THREAD_EDIT_UPDATE_REQUIRED, state.value.error)
                    assertEquals(listOf(original), state.value.threadEntries[thread])
                    assertEquals(draft, state.value.drafts[key])
                    assertNull(state.value.lastRecall)
                    assertNull(state.value.threadSends[task.id])
                } else {
                    val recalled = state.value.drafts.getValue(key)
                    if (lastSlot) {
                        assertEquals(key, state.value.lastRecall?.draftKey)
                        assertEquals(recalled, savedDrafts[key])
                        editDraft("another", "The slot is available again")
                        assertEquals(64, state.value.drafts.size)
                    }
                    sendToThread(BOT, task.id, thread, key, recalled.text, acceptedLink = { link })
                    actions[threadDraftSendKey(key)]?.join()
                    val writes = listOf("recallQueuedForEdit", "uploadToExpectedThread")
                    if (mode == FreshEdit.UploadRefused) {
                        assertEquals(writes, calls)
                        assertEquals(recalled, state.value.drafts[key])
                        assertEquals(THREAD_EDIT_UPDATE_REQUIRED, state.value.threadDraftNotice?.message)
                    } else {
                        assertEquals(writes + "sendToExpectedThread", calls)
                        assertNull(state.value.drafts[key])
                    }
                    if (mode == FreshEdit.SendRefused) {
                        val held = state.value.threadSends.getValue(task.id).single()
                        assertEquals(recalled.nonce, held.nonce)
                        assertEquals(thread, held.expectedThreadId)
                        assertEquals(THREAD_EDIT_UPDATE_REQUIRED, held.error)
                    } else assertNull(state.value.threadSends[task.id])
                }
            }
        }
    }

    private enum class OriginalDelivery { Queued, Sent, Unconfirmed, Absent, Steered, OlderHost }

    @Test fun sendingAPersistedQueuedEditChecksTheExactOriginalAfterRestore() {
        for (delivery in OriginalDelivery.entries) withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            val thread = original.botId
            val requests = mutableListOf<String>()
            withHistoryStream(308, 0) {
                state.first { it.threadRetrySync() != null }
                val link = ThreadDraftLink(requireNotNull(state.value.threadRetrySync()), { true }) { method, _, payload ->
                    requests += method
                    val request = payload().jsonObject
                    when (method) {
                        "history" -> {
                            assertEquals(thread, request.text("botId"))
                            assertEquals(original.seq + 1, request.before())
                            assertEquals(1L, request.getValue("limit").jsonPrimitive.long)
                            when (delivery) {
                                OriginalDelivery.Sent -> page(original.copy(rev = 308, data = buildJsonObject { put("status", "sent") }))
                                OriginalDelivery.Unconfirmed -> throw IOException("History unavailable")
                                OriginalDelivery.Absent -> page(original.copy(id = "another-entry"))
                                else -> page(original)
                            }
                        }
                        "recallQueuedForEdit" -> {
                            assertEquals(BOT, request.text("botId"))
                            assertEquals(task.id, request.text("taskId"))
                            assertEquals(thread, request.text("expectedThreadId"))
                            assertEquals(original.id, request.text("entryId"))
                            if (delivery == OriginalDelivery.OlderHost) throw HostError(404, "unknown method")
                            if (delivery == OriginalDelivery.Steered) body("refused" to "sending")
                            else JsonObject(original.data - "status")
                        }
                        "sendToExpectedThread" -> {
                            assertEquals(draft.text, request.text("text"))
                            assertEquals(thread, request.text("expectedThreadId"))
                            assertEquals(draft.nonce, request.text("clientNonce"))
                            assertEquals(draft.files.single().upload, (request["attachments"] as JsonArray).single().jsonPrimitive.content)
                            sentThreadEntry(original, draft.nonce)
                        }
                        else -> error("Unexpected call: $method")
                    }
                }
                var cleared = 0
                suspend fun submit() {
                    sendToThread(BOT, task.id, thread, draft.botId, draft.text, acceptedLink = { link }) { cleared++ }
                    actions[threadDraftSendKey(draft.botId)]?.join()
                }
                submit()
                val maySend = delivery == OriginalDelivery.Queued || delivery == OriginalDelivery.Absent
                val recaptures = listOf(OriginalDelivery.Queued, OriginalDelivery.Steered, OriginalDelivery.OlderHost)
                val read = if (delivery in recaptures) listOf("history", "recallQueuedForEdit")
                    else listOf("history")
                assertEquals(read, requests)
                assertEquals(0, cleared)
                assertNull(state.value.threadSends[task.id])
                assertEquals(draft, state.value.drafts.getValue(draft.botId).let {
                    it.copy(threadRecalls = it.threadRecalls.map { recall -> recall.copy(recalledOn = null, checkedOn = null) })
                })
                assertEquals(when {
                    maySend -> THREAD_DRAFT_READY
                    delivery == OriginalDelivery.Sent -> THREAD_DRAFT_ALREADY_SENT
                    delivery == OriginalDelivery.OlderHost -> THREAD_EDIT_UPDATE_REQUIRED
                    else -> THREAD_DRAFT_UNCONFIRMED
                }, state.value.threadDraftNotice?.message)

                submit()
                if (maySend) {
                    assertEquals(read + "sendToExpectedThread", requests)
                    assertEquals(1, cleared)
                    assertNull(state.value.drafts[draft.botId])
                } else {
                    assertEquals(read + read, requests)
                    assertEquals(0, cleared)
                    assertEquals(draft, state.value.drafts[draft.botId])
                }
            }
        }
    }

    @Test fun aLateQueuedHistoryReplyCannotRecaptureAfterTheMirrorOrThreadChanges() {
        for (change in listOf("restore", "move", "missing", "different host", "different computer")) {
            withStore(query = { page() }, head = 310, chatOpen = false) {
                val (task, original, draft) = restoredQueuedDraft()
                withHistoryStream(308, 0) {
                    state.first { it.threadRetrySync() != null }
                    val asked = CompletableDeferred<Unit>()
                    val reply = CompletableDeferred<JsonElement>()
                    var calls = 0
                    val link = ThreadDraftLink(requireNotNull(state.value.threadRetrySync()), { true }) { method, _, payload ->
                        calls++
                        assertEquals("history", method)
                        payload()
                        asked.complete(Unit)
                        reply.await()
                    }
                    sendToThread(BOT, task.id, original.botId, draft.botId, draft.text, acceptedLink = { link }) {
                        error("A stale validation must not clear the draft")
                    }
                    asked.await()
                    when (change) {
                        "restore" -> assertTrue(applyMirrorBatch(listOf(hello(305))))
                        "move", "missing" -> {
                            val work = if (change == "move") listOf(task.copy(thread = "moved")) else emptyList()
                            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 309, work = work))))
                            refresh()
                        }
                        "different host" -> mutableState.update { it.copy(historyHostId = "replacement") }
                        "different computer" -> mutableState.update { it.copy(computer = it.computer.copy(id = "BBBBBBBBBBBBBBBBBBBBBB")) }
                    }
                    reply.complete(page(original))
                    actions[threadDraftSendKey(draft.botId)]?.join()
                    assertEquals(1, calls)
                    assertEquals(draft, state.value.drafts[draft.botId])
                    assertEquals(THREAD_DRAFT_UNCONFIRMED, state.value.threadDraftNotice?.message)
                    assertNull(state.value.threadSends[task.id])
                }
            }
        }
    }

    @Test fun aConfirmedDraftIsNotClearedIfTheMirrorChangesWhileWaitingToWrite() =
        withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            withHistoryStream(308, 0) {
                state.first { it.threadRetrySync() != null }
                val waitingToWrite = CompletableDeferred<Unit>()
                val releaseWriter = CompletableDeferred<Unit>()
                var dispatched = false
                val link = ThreadDraftLink(requireNotNull(state.value.threadRetrySync()), { true }) { method, _, payload ->
                    when (method) {
                        "history" -> { payload(); page() }
                        "sendToExpectedThread" -> {
                            waitingToWrite.complete(Unit)
                            releaseWriter.await()
                            payload()
                            dispatched = true
                            sentThreadEntry(original, draft.nonce)
                        }
                        else -> error("Unexpected call: $method")
                    }
                }
                fun submit() = sendToThread(BOT, task.id, original.botId, draft.botId, draft.text, acceptedLink = { link }) {
                    error("A stale write must not clear the draft")
                }
                submit()
                actions[threadDraftSendKey(draft.botId)]?.join()
                assertEquals(THREAD_DRAFT_READY, state.value.threadDraftNotice?.message)
                val ready = state.value.drafts.getValue(draft.botId)
                submit()
                waitingToWrite.await()
                assertTrue(applyMirrorBatch(listOf(hello(305))))
                releaseWriter.complete(Unit)
                actions[threadDraftSendKey(draft.botId)]?.join()
                assertFalse(dispatched)
                assertEquals(ready, state.value.drafts[draft.botId])
                assertEquals(THREAD_DRAFT_UNCONFIRMED, state.value.threadDraftNotice?.message)
                assertNull(state.value.threadSends[task.id])
            }
        }

    @Test fun aHeldEditRetryRechecksItsOriginalAfterAnotherRestore() =
        withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            withHistoryStream(308, 0) {
                state.first { it.threadRetrySync() != null }
                val link = ThreadDraftLink(requireNotNull(state.value.threadRetrySync()), { true }) { method, _, payload ->
                    payload()
                    if (method == "history") page() else throw IOException("Send reply lost")
                }
                repeat(2) {
                    sendToThread(BOT, task.id, original.botId, draft.botId, draft.text, acceptedLink = { link })
                    actions[threadDraftSendKey(draft.botId)]?.join()
                }
            }
            val held = state.value.threadSends.getValue(task.id).single()
            assertEquals(SendStatus.Failed, held.status)
            assertEquals(draft.files, held.files)
            assertEquals(original.id, state.value.threadAttempt(held.nonce)?.threadRecalls?.single()?.entryId)
            assertTrue(applyMirrorBatch(listOf(hello(305))))
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 304, work = listOf(task)))))
            withHistoryStream(305, 0) {
                state.first { it.threadRetrySync() != null }
                val requests = mutableListOf<String>()
                val link = ThreadDraftLink(requireNotNull(state.value.threadRetrySync()), { true }) { method, _, payload ->
                    requests += method
                    payload()
                    page(original.copy(data = buildJsonObject { put("status", "sent") }))
                }
                retryThreadSend(task.id, held) { link }
                actions[threadDraftSendKey(draft.botId)]?.join()
                assertEquals(listOf("history"), requests)
                assertEquals(listOf(held), state.value.threadSends[task.id])
                assertEquals(THREAD_DRAFT_ALREADY_SENT, state.value.threadDraftNotice?.message)
            }
        }

    @Test fun anUnacknowledgedEditRetainsItsFilesAndNonceInAFreshStore() =
        withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            val localFile = withContext(Dispatchers.IO) {
                File(AttachmentFiles.outgoingFolder(local.directory), "reopened-notes").apply { writeText("notes") }
            }
            val files = draft.files + OutgoingFile(localFile.path, "notes.txt", 5)
            updateDraft(draft.copy(files = files))
            val written = CompletableDeferred<JsonObject>()
            withHistoryStream(308, 0) {
                state.first { it.threadRetrySync() != null }
                val link = ThreadDraftLink(requireNotNull(state.value.threadRetrySync()), { true }) { method, _, payload ->
                    val request = payload().jsonObject
                    when (method) {
                        "history" -> page()
                        "uploadToExpectedThread" -> JsonObject(emptyMap())
                        "sendToExpectedThread" -> {
                            written.complete(request)
                            awaitCancellation()
                        }
                        else -> error("Unexpected call: $method")
                    }
                }
                repeat(2) { index ->
                    sendToThread(BOT, task.id, original.botId, draft.botId, draft.text, acceptedLink = { link })
                    if (index == 0) actions[threadDraftSendKey(draft.botId)]?.join() else {
                        val sending = requireNotNull(actions[threadDraftSendKey(draft.botId)])
                        assertEquals(draft.nonce, written.await().text("clientNonce"))
                        draftWriter?.join()
                        val saved = withContext(Dispatchers.IO) { DraftBook(local.directory, id).read().single() }
                        assertEquals(draft.nonce, saved.nonce)
                        assertEquals(files, saved.files)
                        sending.cancelAndJoin()
                    }
                }
            }

            val parent = Job()
            val fresh = AppStore(application, local, state.value.computer, local.contextId, 0, parent, {}, {})
            try {
                fresh.open()
                val recovered = fresh.state.value.threadSends.getValue(task.id).single()
                assertEquals(draft.nonce, recovered.nonce)
                assertEquals(SendStatus.Failed, recovered.status)
                assertEquals(draft.text, recovered.text)
                assertEquals(files, recovered.files)
                assertTrue(fresh.pendingFiles().containsAll(files))
                assertNull(fresh.state.value.drafts[draft.botId])
                assertTrue(localFile.isFile)
                assertTrue(fresh.actions.isEmpty())

                fresh.discardThreadSend(task.id, recovered.nonce)
                fresh.draftWriter?.join()
                assertTrue(withContext(Dispatchers.IO) { DraftBook(local.directory, id).read().isEmpty() })
                assertNull(fresh.state.value.threadSends[task.id])
                // sleep-ok: poll for attachment cleanup within the fixture timeout.
                withTimeout(2_000) { while (localFile.isFile) delay(10) }
            } finally {
                fresh.retire(unregister = false)
                parent.cancel()
            }
        }

    @Test fun aReplacementIsSavedWithTheOlderSendBeforeTheWriteAndRollsBackIfUndispatched() =
        withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            withHistoryStream(308, 0) {
                val sync = requireNotNull(state.first { it.threadRetrySync() != null }.threadRetrySync())
                val held = draft.copy(threadRecalls = draft.threadRecalls.map { it.copy(checkedOn = sync) }).asThreadAttempt(40)
                mutableState.update { it.copy(drafts = mapOf(held.botId to held)).restoringThreadAttempts() }
                persistDrafts()
                draftWriter?.join()
                val entryId = "older-send"
                val removed = original.copy(id = entryId, seq = 34, rev = 308, data = buildJsonObject {
                    put("clientNonce", held.nonce); put("removed", true)
                })
                receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(original.botId, removed)))
                var crashDrafts: List<ComposerDraft>? = null
                val link = ThreadDraftLink(sync, { true }) { method, _, payload ->
                    when (method) {
                        "threadEntries", "history" -> { payload(); page() }
                        "sendToExpectedThread" -> {
                            crashDrafts = withContext(Dispatchers.IO) { requireNotNull(draftBook).read() }
                            throw IOException("Connection dropped before writing the request body")
                        }
                        else -> error("Unexpected call: $method")
                    }
                }
                retryThreadSend(task.id, state.value.threadSends.getValue(task.id).single()) { link }
                actions[threadDraftSendKey(draft.botId)]?.join()
                val replacement = requireNotNull(crashDrafts).single()
                assertTrue(replacement.nonce != held.nonce)
                assertEquals(mapOf(held.nonce to entryId), replacement.priorThreadSends)
                assertEquals(setOf(held.nonce), replacement.priorThreadRemovals)
                assertEquals(held.files, replacement.files)
                assertEquals(held, state.value.threadAttempt(held.nonce))
                assertEquals(ThreadSendEvidence.Removed(entryId), state.value.threadSendEvidence[held.nonce])
                draftWriter?.join()
                assertEquals(held.nonce, withContext(Dispatchers.IO) { requireNotNull(draftBook).read().single().nonce })
            }
        }

    @Test fun resendingARecoveredReplacementChecksBothNoncesBeforeUploadingOrWriting() =
        withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            for (foundInRecent in listOf(false, true)) withHistoryStream(308, 0) {
                val sync = requireNotNull(state.first { it.threadRetrySync() != null }.threadRetrySync())
                val olderId = "older-send"
                val replacement = draft.copy(nonce = UUID.randomUUID().toString(), priorThreadSends = mapOf(draft.nonce to olderId))
                    .asThreadAttempt(40)
                mutableState.update { it.copy(drafts = mapOf(replacement.botId to replacement)).restoringThreadAttempts() }
                val receipt = original.copy(id = if (foundInRecent) "replacement-send" else olderId, seq = 34, rev = 308, data = buildJsonObject {
                    put("clientNonce", if (foundInRecent) replacement.nonce else draft.nonce)
                    put("status", "sent")
                })
                val calls = mutableListOf<String>()
                val link = ThreadDraftLink(sync, { true }) { method, _, payload ->
                    val request = payload().jsonObject
                    calls += method
                    when (method) {
                        "threadEntries" -> {
                            assertEquals(BOT, request.text("botId"))
                            assertEquals(original.botId, request.text("threadId"))
                            if (foundInRecent) page(receipt) else page()
                        }
                        "history" -> {
                            assertEquals(original.botId, request.text("botId"))
                            assertEquals(olderId, request.text("entryId"))
                            page(receipt)
                        }
                        else -> error("Unexpected call: $method")
                    }
                }
                retryThreadSend(task.id, state.value.threadSends.getValue(task.id).single()) { link }
                actions[threadDraftSendKey(draft.botId)]?.join()
                assertEquals(if (foundInRecent) listOf("threadEntries") else listOf("threadEntries", "history"), calls)
                assertTrue(state.value.threadSends.isEmpty())
                draftWriter?.join()
                assertTrue(withContext(Dispatchers.IO) { requireNotNull(draftBook).read().isEmpty() })
            }
        }

    @Test fun confirmedFailedEditRetryPersistsFreshNonceAndChecksTheOldReceiptBeforeAnotherWrite() =
        withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            withHistoryStream(308, 0) {
                val sync = requireNotNull(state.first { it.threadRetrySync() != null }.threadRetrySync())
                val held = draft.copy(threadRecalls = draft.threadRecalls.map { it.copy(checkedOn = sync) }).asThreadAttempt(40)
                mutableState.update {
                    it.copy(drafts = it.drafts - draft.botId + (held.botId to held))
                        .restoringThreadAttempts().retryingThreadSend(task.id, held.nonce)
                }
                persistDrafts()
                val failed = original.copy(id = "failed-edit", seq = 34, rev = 308, data = buildJsonObject {
                    put("clientNonce", held.nonce); put("status", "failed")
                })
                finishThreadDelivery(task.id, ThreadSendOutcome.Sent(failed), held.nonce, sync.epoch)
                var crashCopy: ComposerDraft? = null
                val link = ThreadDraftLink(sync, { true }) { method, _, payload ->
                    when (method) {
                        "threadEntries" -> {
                            val request = payload().jsonObject
                            assertEquals(BOT, request.text("botId"))
                            assertEquals(original.botId, request.text("threadId"))
                            page(failed)
                        }
                        "sendToExpectedThread" -> {
                            val saved = withContext(Dispatchers.IO) { requireNotNull(draftBook).read() }
                            assertEquals("Only the replacement should be saved before dispatch", 1, saved.size)
                            val replacement = saved.single()
                            val request = payload().jsonObject
                            assertEquals(replacement.nonce, request.text("clientNonce"))
                            assertEquals(original.botId, request.text("expectedThreadId"))
                            assertEquals(WireJson.encodeToJsonElement(held.files.map { it.upload }), request["attachments"])
                            crashCopy = replacement
                            throw IOException("Reply lost")
                        }
                        else -> error("Unexpected call: $method")
                    }
                }
                retryThreadSend(task.id, state.value.threadSends.getValue(task.id).single()) { link }
                actions[threadDraftSendKey(draft.botId)]?.join()
                val replacement = requireNotNull(crashCopy)
                assertTrue(replacement.nonce != held.nonce)
                assertEquals(mapOf(held.nonce to failed.id), replacement.priorThreadSends)
                assertEquals(held.files, replacement.files)
                val calls = mutableListOf<String>()
                val restored = failed.copy(rev = 307, data = buildJsonObject {
                    put("clientNonce", held.nonce); put("status", "queued")
                })
                val recovery = ThreadDraftLink(sync, { true }) { method, _, payload ->
                    calls += method
                    val request = payload().jsonObject
                    when (method) {
                        "threadEntries" -> page()
                        "history" -> {
                            assertEquals(failed.id, request.text("entryId"))
                            assertEquals(original.botId, request.text("botId"))
                            page(restored)
                        }
                        else -> error("Recovered edits must not write: $method")
                    }
                }
                retryThreadSend(task.id, state.value.threadSends.getValue(task.id).single()) { recovery }
                actions[threadDraftSendKey(draft.botId)]?.join()
                assertEquals(listOf("threadEntries", "history"), calls)
                assertNull(state.value.threadSends[task.id])
            }
        }

    @Test fun aMissingEditAttachmentRestoresOnlyTheReadableDraftAfterExactFailure() {
        for (newerComposer in listOf(false, true)) withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            val failed = editReceipt(original, draft.nonce, "failed")
            val held = restoreEditWithMissingAttachment(draft, failed)
            val remaining = held.files.drop(1)
            val newer = ComposerDraft(draft.botId, "Newer input")
            withHistoryStream(308, 0) {
                val sync = requireNotNull(state.first { it.threadRetrySync() != null }.threadRetrySync())
                val calls = mutableListOf<String>()
                var insertNewer = newerComposer
                val link = ThreadDraftLink(sync, { true }) { method, _, payload ->
                    val request = payload().jsonObject
                    calls += method
                    when (method) {
                        "threadEntries" -> {
                            assertEquals(body("botId" to BOT, "threadId" to original.botId), request)
                            page()
                        }
                        "history" -> {
                            assertEquals(body("botId" to original.botId, "entryId" to failed.id), request)
                            if (insertNewer) {
                                insertNewer = false
                                updateDraft(newer)
                            }
                            page(failed)
                        }
                        else -> error("Recovery must not send or upload: $method")
                    }
                }
                suspend fun retry() {
                    calls.clear()
                    retryThreadSend(task.id, state.value.threadSends.getValue(task.id).single()) { link }
                    actions[threadDraftSendKey(draft.botId)]?.join()
                    assertEquals(listOf("threadEntries", "history"), calls)
                }
                retry()
                if (newerComposer) {
                    repeat(2) { index ->
                        if (index > 0) retry()
                        val after = state.value
                        assertEquals(newer, after.drafts[draft.botId])
                        val pending = after.threadSends.getValue(task.id).single()
                        assertEquals(SendStatus.Failed, pending.status)
                        assertEquals(held.nonce, pending.nonce)
                        assertEquals(held.files, pending.files)
                        assertNull(after.lastRecall)
                        assertEquals(held, after.threadAttempt(held.nonce))
                    }
                    draftWriter?.join()
                    assertEquals(setOf(newer, held), withContext(Dispatchers.IO) { requireNotNull(draftBook).read().toSet() })
                    editDraft(draft.botId, "")
                    retry()
                }
                val after = state.value
                assertNull(after.threadSends[task.id])
                assertNull(after.threadAttempt(held.nonce))
                assertEquals(draft.botId, after.lastRecall?.draftKey)
                val recovered = after.drafts.getValue(draft.botId)
                assertTrue(recovered.nonce != held.nonce)
                assertEquals(held.text, recovered.text)
                assertEquals(remaining, recovered.files)
                assertEquals(listOf("missing.txt"), recovered.missingThreadEditFiles)
                assertEquals(held.pasted, recovered.pasted)
                assertEquals(held.threadRecalls, recovered.threadRecalls)
                assertEquals(mapOf(held.nonce to failed.id), recovered.priorThreadSends)
                assertTrue(recovered.repairedThreadEdit)
                draftWriter?.join()
                withContext(Dispatchers.IO) {
                    assertEquals(after.drafts, requireNotNull(draftBook).recover(emptySet()).associateBy { it.botId })
                    assertTrue(File(remaining.single { it.upload == null }.path).isFile)
                }
            }
        }
    }

    @Test fun aMissingEditAttachmentKeepsTheHoldOnUncertainHistoryButDeliveryConsumesIt() =
        withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            val failed = editReceipt(original, draft.nonce, "failed")
            val held = restoreEditWithMissingAttachment(draft, failed)
            withHistoryStream(308, 0) {
                val sync = requireNotNull(state.first { it.threadRetrySync() != null }.threadRetrySync())
                suspend fun retry(vararg rows: Entry, invalidateLink: Boolean = false) {
                    val calls = mutableListOf<String>()
                    var current = true
                    val link = ThreadDraftLink(sync, { current }) { method, _, payload ->
                        payload()
                        calls += method
                        current = !invalidateLink
                        page(*rows)
                    }
                    retryThreadSend(task.id, state.value.threadSends.getValue(task.id).single()) { link }
                    actions[threadDraftSendKey(draft.botId)]?.join()
                    assertEquals(listOf("threadEntries"), calls)
                }
                val sent = editReceipt(original, draft.nonce, "sent")
                retry(failed, invalidateLink = true)
                assertEquals(held, state.value.threadAttempt(held.nonce))
                retry(failed.copy(rev = failed.rev - 1))
                assertEquals(held, state.value.threadAttempt(held.nonce))
                retry(failed, sent)
                assertEquals(held, state.value.threadAttempt(held.nonce))
                assertNull(state.value.drafts[draft.botId])
                retry(sent)
                assertNull(state.value.threadAttempt(held.nonce))
                assertNull(state.value.threadSends[task.id])
                assertNull(state.value.drafts[draft.botId])
                draftWriter?.join()
                assertTrue(withContext(Dispatchers.IO) { requireNotNull(draftBook).read().isEmpty() })
            }
        }

    @Test fun aRepairedEditRechecksBothAttemptIdentitiesAfterRelaunchBeforeSending() =
        withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            val (earlier, failed) = repairEditAfterMissingAttachment(task, original, draft)

            val parent = Job()
            val fresh = AppStore(application, local, state.value.computer, local.contextId, 0, parent, {}, {})
            try {
                fresh.open()
                fresh.applyMirrorBatch(listOf(hello(308), MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 306, work = listOf(task)))))
                fresh.refresh()
                fresh.watchThread(original.botId)
                fresh.mutableState.update { it.copy(threadEntries = mapOf(original.botId to emptyList())) }
                fresh.withHistoryStream(308, 0) {
                    val sync = requireNotNull(fresh.state.first { it.threadRetrySync() != null }.threadRetrySync())
                    val repaired = fresh.state.value.drafts.getValue(draft.botId)
                    val prior = mapOf(draft.nonce to earlier.id, requireNotNull(failed.clientNonce) to failed.id)
                    assertEquals(prior, repaired.priorThreadSends)
                    assertEquals(setOf(draft.nonce), repaired.priorThreadRemovals)
                    assertEquals(2, repaired.files.size)
                    assertEquals(listOf("missing.txt"), repaired.missingThreadEditFiles)

                    suspend fun assertMissingFilesBlockSend() {
                        val calls = mutableListOf<String>()
                        val link = ThreadDraftLink(sync, { true }) { method, _, payload ->
                            calls += method
                            payload()
                            page(failed)
                        }
                        val before = fresh.state.value.drafts.getValue(draft.botId)
                        fresh.sendToThread(BOT, task.id, original.botId, draft.botId, before.text, acceptedLink = { link })
                        fresh.actions[threadDraftSendKey(draft.botId)]?.join()
                        assertTrue(calls.isEmpty())
                        assertEquals(THREAD_DRAFT_MISSING_FILES, fresh.state.value.threadDraftNotice?.message)
                        assertEquals(before, fresh.state.value.drafts[draft.botId])
                        assertTrue(fresh.state.value.threadSends.isEmpty())
                    }
                    assertMissingFilesBlockSend()
                    val replacement = withContext(Dispatchers.IO) {
                        val file = File(AttachmentFiles.outgoingFolder(local.directory), "replacement").apply { writeText("new file") }
                        OutgoingFile(file.path, "missing.txt", file.length())
                    }
                    fresh.addDraftFiles(draft.botId, listOf(replacement))
                    assertMissingFilesBlockSend()
                    fresh.removeMissingThreadEditFile(draft.botId, "missing.txt")
                    val ready = fresh.state.value.drafts.getValue(draft.botId)
                    assertTrue(ready.missingThreadEditFiles.isEmpty())
                    assertNull(fresh.state.value.threadDraftNotice)
                    fresh.draftWriter?.join()
                    withContext(Dispatchers.IO) {
                        assertEquals(ready, DraftBook(local.directory, id).read().single())
                        assertEquals("notes", File(repaired.files.single { it.upload == null }.path).readText())
                        assertEquals("new file", File(replacement.path).readText())
                    }

                    suspend fun submit(link: ThreadDraftLink) {
                        fresh.sendToThread(BOT, task.id, original.botId, draft.botId, ready.text, acceptedLink = { link })
                        fresh.actions[threadDraftSendKey(draft.botId)]?.join()
                    }
                    val accepted = earlier.copy(data = JsonObject(earlier.data + ("status" to JsonPrimitive("sent"))))
                    val sending = earlier.copy(data = JsonObject(earlier.data + ("steering" to JsonPrimitive(true))))
                    val malformed = JsonObject(emptyMap())
                    for (exact in listOf(page(earlier), page(accepted), page(sending), page(earlier.copy(botId = "wrong-thread")),
                        page(earlier.copy(id = "wrong-id")), page(earlier.copy(data = failed.data)), malformed, null)) {
                        val calls = mutableListOf<String>()
                        submit(ThreadDraftLink(sync, { true }) { method, _, payload ->
                            val request = payload().jsonObject
                            calls += method
                            when (method) {
                                "threadEntries" -> page(failed)
                                "history" -> {
                                    assertEquals(earlier.id, request.text("entryId"))
                                    exact ?: throw IOException("Read interrupted")
                                }
                                else -> error("A hold must not send or upload: $method")
                            }
                        })
                        assertEquals(listOf("threadEntries", "history"), calls)
                        assertEquals(ready, fresh.state.value.drafts[draft.botId])
                        assertTrue(fresh.state.value.threadSends.isEmpty())
                    }

                    var writes = 0
                    var restoredDuringUpload = false
                    var restoreOnUpload = true
                    val uploads = mutableMapOf<String, String>()
                    val link = ThreadDraftLink(sync, { true }) { method, _, payload ->
                        val request = payload().jsonObject
                        when (method) {
                            "threadEntries" -> if (restoredDuringUpload) page(accepted, failed) else page(failed)
                            "history" -> page()
                            "uploadToExpectedThread" -> {
                                restoredDuringUpload = restoreOnUpload
                                uploads[requireNotNull(request.text("name"))] = requireNotNull(request.text("uploadId"))
                                JsonObject(emptyMap())
                            }
                            "sendToExpectedThread" -> {
                                val saved = withContext(Dispatchers.IO) { DraftBook(local.directory, id).read().single() }
                                assertEquals(prior, saved.priorThreadSends)
                                assertEquals(setOf(draft.nonce), saved.priorThreadRemovals)
                                assertEquals(ready.nonce, request.text("clientNonce"))
                                val attachments = request.getValue("attachments").jsonArray
                                assertEquals(3, attachments.size)
                                assertEquals("original-upload", attachments.first().jsonPrimitive.content)
                                assertEquals(uploads.getValue(replacement.name), attachments.last().jsonPrimitive.content)
                                writes++
                                buildJsonObject { put("entry", WireJson.encodeToJsonElement(editReceipt(original, ready.nonce, "queued")
                                    .copy(id = "repaired-send", seq = 35, rev = 309))) }
                            }
                            else -> error("Unexpected call: $method")
                        }
                    }
                    submit(link)
                    assertEquals(0, writes)
                    assertEquals(THREAD_DRAFT_READY, fresh.state.value.threadDraftNotice?.message)
                    submit(link)
                    assertEquals(0, writes)
                    assertEquals(THREAD_DRAFT_ALREADY_SENT, fresh.state.value.threadDraftNotice?.message)
                    assertEquals(prior, fresh.state.value.drafts[draft.botId]?.priorThreadSends)

                    restoreOnUpload = false
                    restoredDuringUpload = false
                    submit(link)
                    assertEquals(1, writes)
                    assertNull(fresh.state.value.drafts[draft.botId])
                }
            } finally {
                fresh.retire(unregister = false)
                parent.cancel()
            }
        }

    @Test fun replacingTheLastMissingAttachmentAfterRelaunchChecksBothPriorSends() =
        withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            val (earlier, failed) = repairEditAfterMissingAttachment(task, original, draft)
            val key = threadDraftKey(BOT, task.id)
            val repaired = state.value.drafts.getValue(key)
            val prior = mapOf(draft.nonce to earlier.id, requireNotNull(failed.clientNonce) to failed.id)
            assertEquals(prior, repaired.priorThreadSends)
            assertEquals(setOf(draft.nonce), repaired.priorThreadRemovals)

            editDraft(key, "")
            for (file in repaired.files) {
                removeDraftFile(key, file)
                actions["draft-file:${file.key}"]?.join()
            }
            editDraft(BOT, "Ordinary draft")
            editDraft(BOT, "")
            assertNull(state.value.drafts[BOT])
            val emptyEdit = repaired.copy(text = "", files = emptyList(), missingThreadEditFiles = emptyList())
            assertEquals(emptyEdit.copy(missingThreadEditFiles = listOf("missing.txt")), state.value.drafts[key])
            removeMissingThreadEditFile(key, "missing.txt")
            draftWriter?.join()
            assertEquals(emptyEdit, state.value.drafts[key])
            assertEquals(emptyEdit, withContext(Dispatchers.IO) { DraftBook(local.directory, id).read().single() })

            val parent = Job()
            val fresh = AppStore(application, local, state.value.computer, local.contextId, 0, parent, {}, {})
            try {
                fresh.open()
                assertEquals(emptyEdit, fresh.state.value.drafts[key])
                fresh.applyMirrorBatch(listOf(hello(308), MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 306, work = listOf(task)))))
                fresh.refresh()
                fresh.watchThread(original.botId)
                fresh.mutableState.update { it.copy(threadEntries = mapOf(original.botId to emptyList())) }
                fresh.withHistoryStream(308, 0) {
                    val sync = requireNotNull(fresh.state.first { it.threadRetrySync() != null }.threadRetrySync())
                    val sent = earlier.copy(data = JsonObject(earlier.data + ("status" to JsonPrimitive("sent"))))
                    val calls = mutableListOf<Pair<String, JsonObject>>()
                    val link = ThreadDraftLink(sync, { true }) { method, _, payload ->
                        val request = payload().jsonObject
                        calls += method to request
                        when (method) {
                            "threadEntries" -> page()
                            "history" -> when (request.text("entryId")) {
                                earlier.id -> page(sent)
                                failed.id -> page(failed)
                                else -> error("Unexpected receipt check: $request")
                            }
                            else -> error("A restored send must not upload or write: $method")
                        }
                    }
                    var linkReads = 0
                    var queued = false
                    suspend fun submit() {
                        fresh.sendToThread(BOT, task.id, original.botId, key, "", acceptedLink = { linkReads++; link }, onQueued = { queued = true })
                        fresh.actions[threadDraftSendKey(key)]?.join()
                    }
                    submit()
                    assertEquals(0, linkReads)
                    assertFalse(queued)
                    assertTrue(fresh.state.value.threadSends.isEmpty())

                    val replacement = withContext(Dispatchers.IO) {
                        val file = File(AttachmentFiles.outgoingFolder(local.directory), "replacement").apply { writeText("new file") }
                        OutgoingFile(file.path, "missing.txt", file.length())
                    }
                    fresh.addDraftFiles(key, listOf(replacement))
                    submit()
                    assertEquals(listOf(
                        "threadEntries" to body("botId" to BOT, "threadId" to original.botId),
                        "history" to body("botId" to original.botId, "entryId" to earlier.id),
                        "history" to body("botId" to original.botId, "entryId" to failed.id),
                    ), calls)
                    assertEquals(THREAD_DRAFT_ALREADY_SENT, fresh.state.value.threadDraftNotice?.message)
                    assertFalse(queued)
                    assertTrue(fresh.state.value.threadSends.isEmpty())
                    assertEquals(emptyEdit.copy(files = listOf(replacement)), fresh.state.value.drafts[key])
                }
            } finally {
                fresh.retire(unregister = false)
                parent.cancel()
            }
        }

    @Test fun discardingAnEmptyOrFilledRepairedEditOnAMovedTaskStaysDiscardedAfterRelaunch() {
        for (empty in listOf(true, false)) withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            repairEditAfterMissingAttachment(task, original, draft)
            val key = draft.botId
            val repaired = state.value.drafts.getValue(key)
            val shared = repaired.files.single { it.upload == null }
            val replacementThread = "replacement-thread"
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 309, work = listOf(task.copy(thread = replacementThread))))))
            refresh()
            assertEquals(replacementThread, state.value.threadDraftTask(BOT, task.id)?.thread)

            if (empty) {
                editDraft(key, "")
                repaired.files.forEach { file -> removeDraftFile(key, file); actions["draft-file:${file.key}"]?.join() }
                removeMissingThreadEditFile(key, "missing.txt")
            }
            val expected = state.value.drafts.getValue(key)
            assertTrue(expected.repairedThreadEdit)
            assertEquals(2, expected.priorThreadSends.size)
            assertEquals(empty, expected.text.isEmpty() && expected.files.isEmpty() && expected.missingThreadEditFiles.isEmpty())
            val privateFile = if (empty) null else withContext(Dispatchers.IO) {
                val file = File(AttachmentFiles.outgoingFolder(local.directory), "discard-only.txt").apply { writeText("discard") }
                OutgoingFile(file.path, file.name, file.length())
            }
            if (privateFile != null) addDraftFiles(key, listOf(privateFile))

            val ordinary = ComposerDraft(BOT, "Another draft")
            val parked = Recalled("Saved reply", emptyList(), null, emptyList(), null)
                .asParkedThreadRecall(draft.threadRecalls.single().copy(entryId = "parked-reply"))
            val attempt = draft.copy(nonce = UUID.randomUUID().toString()).asThreadAttempt(42)
            val kept = listOf(ordinary, parked, attempt)
            kept.forEach { updateDraft(it) }
            val pending = PendingSend(UUID.randomUUID().toString(), BOT, "Waiting in chat", 41, SendStatus.Failed,
                files = if (empty) emptyList() else listOf(shared))
            savePending(pending)
            mutableState.update {
                it.restoringThreadAttempts().copy(threadDraftNotice = ThreadDraftNotice(key, THREAD_DRAFT_UNCONFIRMED))
            }
            val threadSends = state.value.threadSends
            assertEquals(1, threadSends.getValue(task.id).size)
            assertEquals(key, state.value.lastRecall?.draftKey)

            discardRepairedThreadEdit(state.value.drafts.getValue(key))
            actions[threadDraftSendKey(key)]?.join()
            assertNull(state.value.drafts[key])
            assertNull(state.value.lastRecall)
            assertNull(state.value.threadDraftNotice)
            assertEquals(threadSends, state.value.threadSends)
            assertEquals(listOf(pending), state.value.pending)
            assertEquals(kept.toSet(), withContext(Dispatchers.IO) {
                if (privateFile != null) {
                    assertFalse(File(privateFile.path).exists())
                    assertEquals("notes", File(shared.path).readText())
                }
                DraftBook(local.directory, id).read().toSet()
            })

            val parent = Job()
            val fresh = AppStore(application, local, state.value.computer, local.contextId, 0, parent, {}, {})
            try {
                fresh.open()
                assertEquals(kept.associateBy { it.botId }, fresh.state.value.drafts)
                assertEquals(threadSends, fresh.state.value.threadSends)
                assertEquals(listOf(pending), fresh.state.value.pending)
                fresh.editDraft(key, "Fresh unrelated message")
                val newDraft = fresh.state.value.drafts.getValue(key)
                assertTrue(newDraft.threadRecalls.isEmpty() && newDraft.priorThreadSends.isEmpty())
                assertFalse(newDraft.repairedThreadEdit)
                var queued = false
                var editChecks = 0
                fresh.sendToThread(BOT, task.id, replacementThread, key, newDraft.text, acceptedLink = { editChecks++; null }) { queued = true }
                assertTrue(queued)
                assertEquals(0, editChecks)
                assertNull(fresh.state.value.drafts[key])
                assertEquals(newDraft.text, fresh.state.value.threadSends.getValue(task.id).single { it.expectedThreadId == replacementThread }.text)
            } finally {
                fresh.retire(unregister = false)
                parent.cancel()
            }
        }
    }

    @Test fun aStaleDiscardDoesNotEraseALateRecallOrRunWhileLoadingOrSending() =
        withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            repairEditAfterMissingAttachment(task, original, draft)
            val key = draft.botId
            val shown = state.value.drafts.getValue(key)
            mutableState.update { it.copy(loading = true) }
            discardRepairedThreadEdit(shown)
            assertNull(actions[threadDraftSendKey(key)])
            mutableState.update { it.copy(loading = false) }
            val sending = CompletableDeferred<Unit>()
            assertTrue(action(threadDraftSendKey(key)) { sending.await() })
            val sendAction = requireNotNull(actions[threadDraftSendKey(key)])
            discardRepairedThreadEdit(shown)
            assertSame(sendAction, actions[threadDraftSendKey(key)])
            sending.complete(Unit)
            sendAction.join()
            assertEquals(shown, state.value.drafts[key])

            val ordinary = ComposerDraft(BOT, "Ordinary draft")
            updateDraft(ordinary)
            discardRepairedThreadEdit(ordinary)
            assertEquals(ordinary, state.value.drafts[BOT])
            withHistoryStream(309, 0) {
                state.first { it.threadRetrySync() != null }
                val next = original.copy(id = "another-queued-row", seq = 35, rev = 309, data = buildJsonObject {
                    put("text", "Another queued reply"); put("status", "queued")
                })
                receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(next.botId, next)))
                coroutineScope {
                    val asked = CompletableDeferred<Unit>()
                    val reply = CompletableDeferred<Unit>()
                    val recall = launch {
                        recallThreadQueued(next, key, BOT, task.id) { _, checkTarget ->
                            checkTarget(state.value)
                            asked.complete(Unit)
                            reply.await()
                            recalled(next.data)
                        }
                    }
                    asked.await()
                    val discard = historyChanges.withLock {
                        reply.complete(Unit)
                        yield()
                        discardRepairedThreadEdit(shown)
                        requireNotNull(actions[threadDraftSendKey(key)])
                    }
                    recall.join()
                    discard.join()
                }
                val merged = state.value.drafts.getValue(key)
                assertEquals(shown.nonce, merged.nonce)
                assertEquals(shown.priorThreadSends, merged.priorThreadSends)
                assertEquals(shown.threadRecalls.map { it.entryId } + next.id, merged.threadRecalls.map { it.entryId })
                assertTrue(merged.text.startsWith("Another queued reply"))
                assertEquals(key, state.value.lastRecall?.draftKey)
                draftWriter?.join()
                val saved = withContext(Dispatchers.IO) { DraftBook(local.directory, id).read().single { it.botId == key } }
                assertEquals(merged.text, saved.text)
                assertEquals(merged.threadRecalls.map { it.entryId }, saved.threadRecalls.map { it.entryId })
            }
        }

    private suspend fun AppStore.repairEditAfterMissingAttachment(task: WorkTask, original: Entry, draft: ComposerDraft): Pair<Entry, Entry> {
        val earlier = editReceipt(original, draft.nonce, "queued").copy(id = "earlier-edit", seq = 32, rev = 307)
        val next = UUID.randomUUID().toString()
        val failed = editReceipt(original, next, "failed")
        withHistoryStream(308, 0) {
            val sync = requireNotNull(state.first { it.threadRetrySync() != null }.threadRetrySync())
            val held = draft.asThreadAttempt(40)
            mutableState.update { it.copy(drafts = mapOf(held.botId to held)).restoringThreadAttempts() }
            val removed = earlier.copy(rev = 308, data = JsonObject(earlier.data + ("removed" to JsonPrimitive(true))))
            receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(original.botId, removed)))
            mutableState.update { it.retryingThreadSend(task.id, held.nonce).preparingThreadRetry(task.id, held.nonce, sync, next) }
            val later = requireNotNull(state.value.threadAttempt(next))
            assertEquals(setOf(draft.nonce), later.priorThreadRemovals)
            restoreEditWithMissingAttachment(later, failed)
            val checked = mutableListOf<String>()
            val link = ThreadDraftLink(sync, { true }) { method, _, payload ->
                val request = payload().jsonObject
                when (method) {
                    "threadEntries" -> page()
                    "history" -> {
                        val entryId = requireNotNull(request.text("entryId"))
                        checked += entryId
                        if (entryId == failed.id) page(failed) else page()
                    }
                    else -> error("Repair must not write: $method")
                }
            }
            retryThreadSend(task.id, state.value.threadSends.getValue(task.id).single()) { link }
            actions[threadDraftSendKey(draft.botId)]?.join()
            assertEquals(listOf(earlier.id, failed.id), checked)
            assertTrue(state.value.threadSends.isEmpty())
            draftWriter?.join()
        }
        return earlier to failed
    }

    private fun editReceipt(original: Entry, nonce: String, status: String) =
        original.copy(id = "edited-entry", seq = 34, rev = 308, data = buildJsonObject {
            put("clientNonce", nonce); put("status", status)
        })

    private suspend fun AppStore.restoreEditWithMissingAttachment(draft: ComposerDraft, failed: Entry): ComposerDraft {
        val held = withContext(Dispatchers.IO) {
            val outgoing = AttachmentFiles.outgoingFolder(local.directory)
            val kept = File(outgoing, "notes.txt").apply { writeText("notes") }
            val lost = File(outgoing, "missing.txt").apply { writeText("missing") }
            val edit = draft.copy(text = "  ${draft.text}  ", pasted = listOf("Original"),
                files = listOf(OutgoingFile(lost.path, lost.name, lost.length())) + draft.files + OutgoingFile(kept.path, kept.name, kept.length()),
                threadEditFailure = ThreadEditFailure(failed.id, failed.rev)).asThreadAttempt(40)
            val book = requireNotNull(draftBook)
            book.save(listOf(edit))
            check(lost.delete())
            book.withoutMissingFiles(book.recover(emptySet())).first.single().also { assertEquals(edit, it) }
        }
        savedDrafts = mapOf(held.botId to held)
        mutableState.update { it.copy(drafts = savedDrafts, lastRecall = null).restoringThreadAttempts() }
        return held
    }

    @Test fun aThreadLoadOnAReplacedAcceptedStreamOffersRetryWithoutApplyingItsReceipt() =
        withStore(query = { page() }, head = 310, chatOpen = false) {
            val (task, original, draft) = restoredQueuedDraft()
            val held = draft.asThreadAttempt(40)
            val online = LinkState.Ready(HostRoute.Direct)
            mutableState.update { it.copy(actualConnection = online, drafts = mapOf(held.botId to held)).restoringThreadAttempts() }
            val asked = CompletableDeferred<Unit>()
            val reply = CompletableDeferred<JsonElement>()
            val oldLoad = CompletableDeferred<Result<Unit>>()
            val epoch = state.value.threadHistoryEpoch
            coroutineScope {
                val loads = this
                withHistoryStream(308, 0) {
                    val sync = requireNotNull(state.first { it.threadRetrySync() != null }.threadRetrySync())
                    val stale = ThreadDraftLink(sync, { true }) { method, _, payload ->
                        assertEquals("threadEntries", method); payload(); asked.complete(Unit); reply.await()
                    }
                    loads.launch { oldLoad.complete(runCatching { loadThread(BOT, original.botId) { stale } }) }
                    asked.await()
                }
                withHistoryStream(308, 0) {
                    val sync = requireNotNull(state.first { it.threadRetrySync() != null }.threadRetrySync())
                    assertEquals(epoch, sync.epoch)
                    assertSame(online, state.value.actualConnection)
                    val obsolete = original.copy(id = "obsolete", seq = 33, rev = 308,
                        data = buildJsonObject { put("clientNonce", held.nonce) })
                    reply.complete(page(obsolete))
                    assertTrue(oldLoad.await().exceptionOrNull() is IOException)
                    assertNull(state.value.threadEntries[original.botId]?.firstOrNull { it.id == obsolete.id })
                    assertEquals(held, state.value.threadAttempt(held.nonce))
                    val live = original.copy(id = "live", seq = 34, rev = 308, data = JsonObject(emptyMap()))
                    receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(original.botId, live)))
                    val current = ThreadDraftLink(sync, { true }) { _, _, payload -> payload(); page() }
                    loadThread(BOT, original.botId) { current }
                    assertTrue(live in state.value.threadEntries[original.botId].orEmpty())
                    assertEquals(held, state.value.threadAttempt(held.nonce))
                }
            }
        }

    private enum class UnqueueReply { Early, Late, Lost }

    @Test fun aMissedRemovalClearsOnlyTheExactlyConfirmedQueueRowAfterCatchUp() {
        for (ack in UnqueueReply.entries) withStore(query = { page() }, chatOpen = false) {
            val (task, queued) = openQueuedThread()
            val other = queued.copy(id = "other-queued", seq = queued.seq + 1, rev = 305)
            val recent = List(500) { row(800L + it, 310L + it).copy(botId = queued.botId, kind = "agent") }
            val removed = CompletableDeferred<Unit>()
            val releaseReply = CompletableDeferred<Unit>()
            val requests = mutableListOf<String>()
            withHistoryStream(305, 0) {
                state.first { it.threadRetrySync() != null }
                val link = threadRpc { method, request ->
                    assertEquals("unqueue", method)
                    assertEquals(body("botId" to BOT, "taskId" to task.id, "entryId" to queued.id), request)
                    requests += method
                    removed.complete(Unit)
                    if (ack == UnqueueReply.Late) releaseReply.await()
                    if (ack == UnqueueReply.Lost) throw IOException("Connection dropped after Remove")
                    JsonObject(emptyMap())
                }
                unqueueThread(BOT, task.id, queued) { link }
                removed.await()
                if (ack != UnqueueReply.Late) actions[queuedKey(queued)]?.join()
                receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(other.botId, other)))
                assertEquals(listOf(queued, other), threadTranscript(state.value.threadEntries.getValue(queued.botId)).queue(true))
            }

            withHistoryStream(810, 1) { events ->
                events.send(workEvent(task, 810))
                state.first { it.threadRetrySync() != null && it.mirrorRevision == 810L }
                val link = threadRpc { method, request ->
                    requests += method
                    when (method) {
                        "threadEntries" -> {
                            assertEquals(body("botId" to BOT, "threadId" to queued.botId), request)
                            page(*recent.toTypedArray())
                        }
                        "history" -> {
                            assertEquals(queued.botId, request.text("botId"))
                            assertEquals(queued.seq + 1, request.before())
                            assertEquals(1L, request.getValue("limit").jsonPrimitive.long)
                            assertNull(request["entryId"])
                            assertEquals(listOf(queued, other), threadTranscript(state.value.threadEntries.getValue(queued.botId)).queue(true))
                            val preceding = row(queued.seq - 1, queued.rev - 1).copy(botId = queued.botId, kind = "agent")
                            if (ack == UnqueueReply.Lost) page(preceding) else page()
                        }
                        else -> error("Unexpected request: $method")
                    }
                }
                loadThread(BOT, queued.botId) { link }
                val held = state.value.threadEntries.getValue(queued.botId)
                assertEquals(listOf(other), threadTranscript(held).queue(true))
                assertEquals(listOf(other) + recent, held)
                assertEquals(listOf("unqueue", "threadEntries", "history"), requests)
                receiveThreadHistory(queued.botId, link.sync.epoch, listOf(queued), link)
                receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(queued.botId, queued)))
                assertEquals(held, state.value.threadEntries[queued.botId])
                releaseReply.complete(Unit)
                actions[queuedKey(queued)]?.join()
                assertEquals(held, state.value.threadEntries[queued.botId])
            }
        }
    }

    private enum class QueuedRemovalRace { Unchanged, LiveReordered, LookupReordered, ReorderedDuringLookup, ReorderedAfterAbsence }

    @Test fun aQueuedRemovalSurvivesAnEarlyLookupUntilALaterStreamConfirmsAbsence() {
        for (race in QueuedRemovalRace.entries) withStore(query = { page() }, chatOpen = false) {
            val (task, queued) = openQueuedThread()
            val reordered = queued.copy(rev = 309, turn = queued.turn + 1)
            val sibling = queued.copy(id = "other-queued", seq = queued.seq + 1, rev = 304)
            receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(queued.botId, sibling)))
            val requests = mutableListOf<String>()
            val lookup = buildJsonObject { put("botId", queued.botId); put("beforeSeq", queued.seq + 1); put("limit", 1) }
            withHistoryStream(305, 0) {
                state.first { it.threadRetrySync() != null }
                val link = threadRpc { method, request ->
                    requests += method
                    assertEquals("unqueue", method)
                    assertEquals(body("botId" to BOT, "taskId" to task.id, "entryId" to queued.id), request)
                    JsonObject(emptyMap())
                }
                unqueueThread(BOT, task.id, queued) { link }
                actions[queuedKey(queued)]?.join()
            }

            val visible = if (race == QueuedRemovalRace.Unchanged) queued else reordered
            withHistoryStream(308, 0) { events ->
                state.first { it.threadRetrySync() != null }
                suspend fun receiveReorder() {
                    events.send(buildJsonObject {
                        put("type", "threadEntry"); put("thread", queued.botId); put("entry", WireJson.encodeToJsonElement(reordered))
                    })
                    state.first { reordered in it.threadEntries[queued.botId].orEmpty() }
                }
                if (race == QueuedRemovalRace.LiveReordered) receiveReorder()
                val link = threadRpc { method, request ->
                    requests += method
                    when (method) {
                        "threadEntries" -> page()
                        "history" -> {
                            assertEquals(lookup, request)
                            when (race) {
                                QueuedRemovalRace.ReorderedDuringLookup -> { receiveReorder(); page() }
                                QueuedRemovalRace.ReorderedAfterAbsence -> page()
                                else -> page(visible)
                            }
                        }
                        else -> error("Unexpected request: $method")
                    }
                }
                loadThread(BOT, queued.botId) { link }
                if (race == QueuedRemovalRace.ReorderedAfterAbsence) {
                    assertEquals(listOf(sibling), state.value.threadEntries[queued.botId])
                    receiveThreadHistory(queued.botId, link.sync.epoch, listOf(queued), link)
                    assertEquals(listOf(sibling), state.value.threadEntries[queued.botId])
                    receiveThreadHistory(queued.botId, link.sync.epoch, listOf(reordered), link)
                }
                assertEquals("$race", listOf(visible, sibling), state.value.threadEntries[queued.botId])
            }

            withHistoryStream(315, 0) {
                state.first { it.threadRetrySync() != null }
                val link = threadRpc { method, request ->
                    requests += method
                    when (method) {
                        "threadEntries" -> page()
                        "history" -> { assertEquals(lookup, request); page() }
                        else -> error("Unexpected request: $method")
                    }
                }
                loadThread(BOT, queued.botId) { link }
                assertEquals("$race", listOf(sibling), state.value.threadEntries[queued.botId])
                assertTrue(state.value.threadSendRemovals.isEmpty())
                receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(queued.botId, visible)))
                assertEquals(listOf(sibling), state.value.threadEntries[queued.botId])
                assertEquals(listOf("unqueue", "threadEntries", "history", "threadEntries", "history"), requests)
            }
        }
    }

    private enum class RemovalCheck {
        LookupSent, LookupCancelled, LookupTold, Stale, WrongIdentity, WrongNonce, WrongThread, Malformed,
        LiveSent, LiveCancelled, LiveRemoved, LiveTold, LiveReplaced, TaskMoved, ComputerChanged, HostChanged, EpochChanged, StreamReplaced
    }

    @Test fun exactRemovalChecksKeepSentRowsAndCannotApplyOutsideTheirScope() {
        for (change in RemovalCheck.entries) withStore(query = { page() }, chatOpen = false) {
            val (task, queued) = openQueuedThread()
            val sent = queued.copy(rev = 310, data = buildJsonObject { put("status", "sent") })
            val cancelled = sent.copy(data = buildJsonObject { put("status", "cancelled") })
            val live = when (change) {
                RemovalCheck.LiveSent -> sent
                RemovalCheck.LiveCancelled -> cancelled
                RemovalCheck.LiveRemoved -> cancelled.copy(data = JsonObject(cancelled.data + ("removed" to JsonPrimitive(true))))
                RemovalCheck.LiveTold -> queued.copy(rev = 310, data = JsonObject(queued.data + ("from" to JsonPrimitive("host"))))
                RemovalCheck.LiveReplaced -> queued.copy(rev = 310, seq = queued.seq + 1)
                else -> null
            }
            withHistoryStream(305, 0) {
                state.first { it.threadRetrySync() != null }
                val link = threadRpc { method, _ ->
                    assertEquals("unqueue", method)
                    JsonObject(emptyMap())
                }
                unqueueThread(BOT, task.id, queued) { link }
                actions[queuedKey(queued)]?.join()
            }
            val asked = CompletableDeferred<Unit>()
            val answer = CompletableDeferred<JsonElement>()
            val read = CompletableDeferred<Result<Unit>>()
            suspend fun finish() {
                answer.complete(when (change) {
                    RemovalCheck.LookupSent -> page(sent)
                    RemovalCheck.LookupCancelled -> page(cancelled)
                    RemovalCheck.LookupTold -> page(sent.copy(data = JsonObject(sent.data + ("from" to JsonPrimitive("host")))))
                    RemovalCheck.Stale -> page(sent.copy(rev = queued.rev - 1))
                    RemovalCheck.WrongIdentity -> page(sent.copy(id = "different"))
                    RemovalCheck.WrongNonce -> page(sent.copy(data = JsonObject(sent.data + ("clientNonce" to JsonPrimitive("different")))))
                    RemovalCheck.WrongThread -> page(sent.copy(id = "preceding", seq = queued.seq - 1, botId = "different-thread"))
                    RemovalCheck.Malformed -> buildJsonObject { put("entries", JsonArray(listOf(JsonPrimitive("row")))) }
                    else -> page()
                })
                read.await().getOrThrow()
                val expected = when (change) {
                    RemovalCheck.LookupSent -> sent
                    RemovalCheck.LookupCancelled -> cancelled
                    else -> live ?: queued
                }
                assertEquals(listOf(expected), state.value.threadEntries[queued.botId])
            }
            coroutineScope {
                val reads = this
                withHistoryStream(310, 0) { events ->
                    state.first { it.threadRetrySync() != null }
                    val link = threadRpc { method, _ ->
                        when (method) {
                            "threadEntries" -> page()
                            "history" -> { asked.complete(Unit); answer.await() }
                            else -> error("Unexpected request: $method")
                        }
                    }
                    reads.launch { read.complete(runCatching { loadThread(BOT, queued.botId) { link } }) }
                    asked.await()
                    live?.let { receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(queued.botId, it))) }
                    when (change) {
                        RemovalCheck.TaskMoved -> {
                            events.send(workEvent(task.copy(thread = "replacement-thread"), 311))
                            state.first { it.threadDraftTask(BOT, task.id)?.thread == "replacement-thread" }
                        }
                        RemovalCheck.ComputerChanged -> mutableState.update { it.copy(computer = it.computer.copy(id = "other-computer")) }
                        RemovalCheck.HostChanged -> mutableState.update { it.copy(historyHostId = "other-host") }
                        RemovalCheck.EpochChanged -> mutableState.update { it.copy(threadHistoryEpoch = it.threadHistoryEpoch + 1) }
                        else -> Unit
                    }
                    if (change != RemovalCheck.StreamReplaced) finish()
                }
                if (change == RemovalCheck.StreamReplaced) withHistoryStream(310, 0) {
                    state.first { it.threadRetrySync() != null }
                    finish()
                }
            }
        }
    }

    @Test fun aFailedQueueLookupDoesNotFailTheLoadedTranscriptAndCanBeRetriedOnRefresh() =
        withStore(query = { page() }, chatOpen = false) {
            val (task, queued) = openQueuedThread(talk = false)
            withHistoryStream(305, 0) {
                state.first { it.threadRetrySync() != null }
                val link = threadRpc { method, _ ->
                    assertEquals("unqueue", method)
                    JsonObject(emptyMap())
                }
                unqueueThread(BOT, task.id, queued) { link }
                actions[queuedKey(queued)]?.join()
            }

            withHistoryStream(310, 0) {
                state.first { it.threadRetrySync() != null }
                val next = row(queued.seq + 1, 310).copy(botId = queued.botId, kind = "agent")
                var lookups = 0
                val asked = CompletableDeferred<Unit>()
                val failLookup = CompletableDeferred<Unit>()
                val loaded = CompletableDeferred<Unit>()
                val link = threadRpc { method, _ ->
                    when (method) {
                        "threadEntries" -> page(next)
                        "history" -> if (++lookups == 1) {
                            asked.complete(Unit)
                            failLookup.await()
                            throw IOException("Lookup timed out")
                        } else page()
                        else -> error("Unexpected request: $method")
                    }
                }
                coroutineScope {
                    val read = async { loadThread(BOT, queued.botId, onLoaded = { loaded.complete(Unit) }) { link } }
                    asked.await()
                    try {
                        assertTrue("transcript reports loaded while the lookup is pending", loaded.isCompleted)
                        assertEquals(listOf(queued, next), state.value.threadEntries[queued.botId])
                    } finally {
                        failLookup.complete(Unit)
                    }
                    read.await()
                }
                assertEquals(listOf(queued, next), state.value.threadEntries[queued.botId])
                assertEquals(1, lookups)
                loadThread(BOT, queued.botId) { link }
                assertEquals(listOf(next), state.value.threadEntries[queued.botId])
                assertEquals(2, lookups)
            }
        }

    private suspend fun AppStore.openQueuedThread(talk: Boolean = true): Pair<WorkTask, Entry> {
        val task = WorkTask("task-1", "Fix login", WorkStatus.Working, thread = "thread-1", talk = talk)
        val queued = row(31, 303).copy(botId = requireNotNull(task.thread), data = buildJsonObject { put("status", "queued") })
        applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 304, work = listOf(task)))))
        refresh()
        watchThread(queued.botId)
        mutableState.update { it.copy(actualConnection = LinkState.Ready(HostRoute.Direct), threadEntries = mapOf(queued.botId to emptyList())) }
        receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(queued.botId, queued)))
        return task to queued
    }

    private fun AppStore.threadRpc(call: suspend (String, JsonObject) -> JsonElement): ThreadDraftLink =
        ThreadDraftLink(requireNotNull(state.value.threadRetrySync()), { true }) { method, _, request ->
            call(method, request().jsonObject)
        }

    @Test fun onlyAConfirmedDeletePurgesSavedEditsOfThatComputerHostAndBot() = withStore(query = { page() }) {
        val target = ThreadDraftTarget(id, "same-host", BOT, "task", "thread")
        val files = withContext(Dispatchers.IO) {
            val folder = AttachmentFiles.outgoingFolder(local.directory)
            listOf("deleted", "shared", "unwritten").map { name ->
                val file = File(folder, name).apply { writeText(name) }
                OutgoingFile(file.path, name, file.length())
            }
        }
        fun edit(forTarget: ThreadDraftTarget, file: OutgoingFile) =
            ComposerDraft(forTarget.draftKey, "Edit", files = listOf(file),
                threadRecalls = listOf(ThreadDraftRecall(forTarget, "entry", 4))).asThreadAttempt(40)
        val deleted = edit(target, files[0])
        val anotherTask = edit(target.copy(taskId = "moved-task"), files[1])
        val unwritten = edit(target.copy(taskId = "just-prepared"), files[2])
        val ordinary = ComposerDraft(BOT, "This bot's ordinary draft")
        val kept = listOf(edit(target.copy(botId = "other-bot"), files[1]), edit(target.copy(hostId = "old-host"), files[1]),
            edit(target.copy(computerId = "BBBBBBBBBBBBBBBBBBBBBB"), files[1]), ComposerDraft("other-bot", "Keep typing"))
        val all = kept + listOf(deleted, anotherTask, ordinary)
        all.forEach { updateDraft(it) }
        mutableState.update { it.restoringThreadAttempts() }
        updateDraft(unwritten)
        val bot = state.value.bots.single { it.id == BOT }
        deleteBot(bot, request = { throw IOException("Delete refused") }) { error("Unexpected confirmation") }
        actions["delete:$BOT"]?.join()
        assertEquals("Delete refused", state.value.error)
        assertEquals((all + unwritten).associateBy { it.botId }, state.value.drafts)

        val reply = CompletableDeferred<String>()
        var confirmed = false
        deleteBot(bot, request = { reply.await() }) { confirmed = true }
        assertFalse(confirmed)
        assertEquals((all + unwritten).associateBy { it.botId }, state.value.drafts)
        reply.complete("same-host")
        actions["delete:$BOT"]?.join()
        assertTrue(confirmed)
        assertEquals(kept.associateBy { it.botId }, state.value.drafts)
        assertEquals(kept.take(2).map { it.nonce }.toSet(), state.value.threadSends.values.flatten().map { it.nonce }.toSet())
        draftWriter?.join()
        withContext(Dispatchers.IO) {
            assertEquals(kept.toSet(), requireNotNull(draftBook).read().toSet())
            // sleep-ok: poll for the existing async attachment cleanup within the fixture timeout.
            while (File(files[0].path).isFile || File(files[2].path).isFile) delay(10)
            assertTrue(File(files[1].path).isFile)
        }
    }

    @Test fun deletingABotWithOnlyAParkedRecallWaitsForItsHost() = withStore(query = { page() }) {
        val target = ThreadDraftTarget(id, "same-host", BOT, "task", "thread")
        fun parked(forTarget: ThreadDraftTarget) =
            Recalled("Kept edit", emptyList(), null, emptyList(), null).asParkedThreadRecall(ThreadDraftRecall(forTarget, "entry", 4))

        val otherComputer = target.copy(computerId = "BBBBBBBBBBBBBBBBBBBBBB")
        val kept = listOf(
            parked(target.copy(hostId = "old-host")),
            parked(target.copy(botId = "other-bot")),
            parked(otherComputer),
            parked(otherComputer.copy(botId = "foreign-bot")),
            ComposerDraft("plain-bot", "Keep typing"),
        )
        val all = (kept + parked(target)).associateBy { it.botId }
        all.values.forEach { updateDraft(it) }
        draftWriter?.join()

        val bot = state.value.bots.single { it.id == BOT }
        val link = LinkState.Ready(HostRoute.Direct)
        withHistoryStream(301, 1, link = link) { events ->
            assertNull(state.value.historyHostId)
            assertNull(botDeletionScope(BOT, link))
            assertEquals(BotDeletionScope(null), botDeletionScope("plain-bot", link))
            assertEquals(BotDeletionScope(null), botDeletionScope("foreign-bot", link))

            events.send(buildJsonObject { put("type", "entry"); put("entry", WireJson.encodeToJsonElement(row(301))) })
            state.first { it.historyHostId == target.hostId }
            assertNull(botDeletionScope(BOT, LinkState.Ready(HostRoute.Direct)))
            val scope = requireNotNull(botDeletionScope(BOT, link))
            assertEquals(target.hostId, scope.hostId)

            deleteBot(bot, request = { throw IOException("Delete refused") }) { error("Unexpected confirmation") }
            actions["delete:$BOT"]?.join()
            assertEquals("Delete refused", state.value.error)
            assertEquals(all, state.value.drafts)

            val reply = CompletableDeferred<Unit>()
            var confirmed = false
            deleteBot(bot, request = { reply.await(); scope.hostId }) { confirmed = true }
            val deleting = requireNotNull(actions["delete:$BOT"])
            assertFalse(confirmed)
            assertEquals(all, state.value.drafts)
            reply.complete(Unit)
            deleting.join()
            assertTrue(confirmed)
            assertEquals(kept.associateBy { it.botId }, state.value.drafts)
            draftWriter?.join()
            assertEquals(kept.toSet(), withContext(Dispatchers.IO) { requireNotNull(draftBook).read().toSet() })
        }
    }

    private suspend fun AppStore.restoredQueuedDraft(): Triple<WorkTask, Entry, ComposerDraft> {
        val thread = "thread-1"
        val task = WorkTask("task-1", "Fix login", WorkStatus.Working, thread = thread, talk = true)
        val key = threadDraftKey(BOT, task.id)
        val original = row(31, rev = 305).copy(botId = thread, data = WireJson.parseToJsonElement(
            """{"text":"Original","status":"queued","attachments":[{"id":"original-upload","name":"report.bin","size":3}]}""",
        ).jsonObject)
        applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 306, work = listOf(task)))))
        watchThread(thread)
        mutableState.update { it.copy(threadEntries = mapOf(thread to emptyList())) }
        withHistoryStream(310, 0) {
            state.first { it.threadRetrySync() != null }
            receiveThreads(listOf(MirrorEvent.ThreadEntryChanged(thread, original)))
            recallThreadQueued(original, key, BOT, task.id) { _, checkTarget ->
                checkTarget(state.value)
                recalled(original.data)
            }
        }
        editDraft(key, "Original with edits")
        draftWriter?.join()
        val saved = withContext(Dispatchers.IO) { requireNotNull(draftBook).read().single() }
        assertEquals(listOf(ThreadDraftRecall(ThreadDraftTarget(id, "same-host", BOT, task.id, thread), original.id, original.seq)), saved.threadRecalls)
        assertEquals(listOf("original-upload"), saved.files.map { it.upload })
        assertEquals("Original with edits", saved.text)
        mutableState.update { it.copy(drafts = mapOf(key to saved)) }
        assertTrue(applyMirrorBatch(listOf(hello(308))))
        applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 306, work = listOf(task)))))
        refresh()
        return Triple(task, original, saved)
    }

    private fun sentThreadEntry(original: Entry, nonce: String) = buildJsonObject {
        put("entry", WireJson.encodeToJsonElement(original.copy(id = "edited-entry", rev = 309,
            data = buildJsonObject { put("clientNonce", nonce); put("status", "queued") })))
    }

    @Test fun aThreadPageDuringSubscribeDoesNotLookLikeARestoreUntilTheNextStream() {
        for (closed in listOf(false, true)) withStore(query = { page() }) {
            val thread = "thread-1"
            val existing = row(30, rev = 340).copy(botId = thread)
            val newer = row(40, rev = 380).copy(botId = thread)
            val live = row(41, rev = 351).copy(botId = thread)
            watchThread(thread)
            mutableState.update { it.copy(threadEntries = mapOf(thread to emptyList())) }
            val epoch = state.value.threadHistoryEpoch
            receiveThreadHistory(thread, epoch, listOf(existing))

            withHistoryStream(350, 0, onSubscribe = {
                receiveThreadHistory(thread, epoch, listOf(newer))
                if (closed) closeThread(thread)
            }) {
                val caughtUp = state.first { it.historyStream != null }
                assertEquals(epoch, caughtUp.threadHistoryEpoch)
                assertEquals(if (closed) null else listOf(existing, newer), caughtUp.threadEntries[thread])
                assertEquals(380L, caughtUp.threadHistoryRevision)
            }

            withHistoryStream(350, 0) { events ->
                val restored = state.first { it.historyStream != null }
                assertEquals(epoch + 1, restored.threadHistoryEpoch)
                assertEquals(if (closed) null else emptyList<Entry>(), restored.threadEntries[thread])
                assertEquals(0L, restored.threadHistoryRevision)
                assertEquals(300L, restored.mirrorRevision)
                if (!closed) {
                    events.send(buildJsonObject {
                        put("type", "threadEntry"); put("thread", thread); put("entry", WireJson.encodeToJsonElement(live))
                    })
                    state.first { it.threadEntries[thread] == listOf(live) }
                }
            }
        }
    }

    @Test fun aRestoreAboveTheEventCursorDropsAnEditReadInAnOlderPage() {
        val original = row(219).copy(data = buildJsonObject { put("text", "Before the edit") })
        val edited = original.copy(rev = 380, data = buildJsonObject { put("text", "Edited later") })
        val cursors = mutableListOf<Long>()
        val reported = mutableListOf<AnalyticsEvent>()
        withStore(query = {
            cursors += it.before()
            page(if (cursors.size == 1) edited else original)
        }) {
            suspend fun applyHello(rev: Long): Boolean {
                val checkpoint = withContext(Dispatchers.IO) { requireNotNull(database).checkpoint() }
                return applyMirrorBatch(listOf(hello(rev)), checkpoint.historyRevision) { reported += it }
            }

            assertFalse(applyHello(390))
            loadHistory()
            requireNotNull(actions[historyKey(BOT)]).join()
            assertEquals(300L, state.value.mirrorRevision)
            assertTrue(edited in state.value.entries)
            assertEquals(HistoryEnd.Complete, state.value.historyEnd[BOT])
            assertFalse(applyHello(380))
            assertTrue(reported.isEmpty())

            assertTrue(applyHello(350))
            assertEquals(listOf(AnalyticsEvent.ChatPageRestoreReset), reported)
            assertEquals(0L, withContext(Dispatchers.IO) { requireNotNull(database).revision() })
            assertNull(state.value.historyEnd[BOT])
            assertFalse(applyHello(350))
            assertEquals(listOf(AnalyticsEvent.ChatPageRestoreReset), reported)
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 1)), MirrorEvent.EntryChanged(row(300))))
            refresh()
            assertEquals(listOf(300L) to false, mirrorHistory())

            loadHistory()
            requireNotNull(actions[historyKey(BOT)]).join()
            assertEquals(listOf(300L, 300L), cursors)
            assertTrue(original in state.value.entries)
            assertEquals(300L, state.value.mirrorRevision)

            assertTrue(applyHello(200))
            assertEquals(listOf(AnalyticsEvent.ChatPageRestoreReset), reported)
        }
    }

    @Test fun mountedApprovalRetriesOnlyAfterAReplacementStreamCatchesUp() {
        for (restored in listOf(false, true)) {
            val asked = CompletableDeferred<Unit>()
            val reply = CompletableDeferred<JsonElement>()
            val cursors = mutableListOf<Long>()
            val head = if (restored) 220L else 302L
            val botRev = if (restored) 3L else 301L
            val approval = row(if (restored) 219 else 299).copy(kind = "permission")
            val task = waitingFor(approval).copy(thread = "thread")
            withStore(query = {
                cursors += it.before()
                if (asked.complete(Unit)) withContext(NonCancellable) { withTimeout(5_000) { reply.await() } }
                else page(approval)
            }, chatOpen = false) {
                applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 2, work = listOf(task)))))
                refresh()
                coroutineScope {
                    val mounted = launch { holdChat(BOT, task.id) }
                    try {
                        val oldPage = withHistoryStream(300, 0) {
                            asked.await()
                            requireNotNull(actions[historyKey(BOT)])
                        }
                        assertNull(state.value.historyStream)
                        if (restored) assertTrue(applyMirrorBatch(listOf(hello(head))))

                        withHistoryStream(head, 2) { events ->
                            events.send(workEvent(task, rev = botRev))
                            state.first { it.bots.any { bot -> bot.rev == botRev } }
                            assertNull(state.value.historyStream)
                            reply.complete(page(row(210, rev = 290)))
                            oldPage.join()
                            assertEquals(listOf(300L), cursors)
                            assertEquals((if (restored) emptyList() else listOf(300L)) to false, mirrorHistory())

                            events.send(buildJsonObject { put("type", "entry"); put("entry", WireJson.encodeToJsonElement(row(head))) })
                            state.first { approval in it.entries }
                            assertEquals(listOf(300L, if (restored) head else 300L), cursors)
                            assertTrue(BOT in residency().full)
                            assertNull(state.value.error)
                            assertNull(state.value.cardRequest)
                        }
                    } finally {
                        reply.complete(page())
                        mounted.cancelAndJoin()
                    }
                }
            }
        }
    }

    @Test fun aMountedThreadChangesApprovalTargetsWithoutRepeatingAnOrdinaryMiss() {
        val asked = CompletableDeferred<Unit>()
        val reply = CompletableDeferred<JsonElement>()
        val cursors = mutableListOf<Long>()
        val firstCard = row(699).copy(kind = "permission")
        val task = waitingFor(firstCard).copy(thread = "thread")
        val next = task.copy(card = TaskCard("missing"))
        withStore(query = {
            val before = it.before()
            cursors += before
            if (asked.complete(Unit)) withContext(NonCancellable) { withTimeout(5_000) { reply.await() } }
            else page(*((before - 100) until before).map { row(it) }.toTypedArray())
        }, head = 700, chatOpen = false) {
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 2, work = listOf(task)))))
            refresh()
            coroutineScope {
                val mounted = launch { holdChat(BOT, task.id) }
                try {
                    withHistoryStream(700, 0) { events ->
                        asked.await()
                        events.send(workEvent(next, rev = 701))
                        state.first { it.bots.any { bot -> bot.work == listOf(next) } }
                        reply.complete(page(firstCard.copy(id = "obsolete")))
                        state.first { current -> current.entries.any { it.seq == 200L } && historyKey(BOT) !in current.busy }

                        events.send(workEvent(next.copy(activity = "Still waiting"), rev = 702))
                        state.first { it.bots.any { bot -> bot.rev == 702L } }
                        assertEquals(listOf(700L, 700L, 600L, 500L, 400L, 300L), cursors)
                        assertEquals((200L..700L).toList() to false, mirrorHistory())
                        assertNull(state.value.error)
                    }
                } finally {
                    reply.complete(page())
                    mounted.cancelAndJoin()
                }
            }
        }
    }

    @Test fun aNonWaitingThreadLoadsTheParentChatWhileOffline() {
        withStore(query = { error("A non-waiting thread has no approval to page") }, chatOpen = false) {
            val task = waitingFor(row(299)).copy(thread = "thread", status = WorkStatus.Working, card = null)
            val rows = (269L until 300L).map { MirrorEvent.EntryChanged(row(it)) }
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 2, work = listOf(task)))) + rows)
            refresh()
            assertFalse(state.value.entries.any { it.seq == 269L })
            coroutineScope {
                val mounted = launch { holdChat(BOT, task.id) }
                try {
                    state.first { it.entries.any { entry -> entry.seq == 269L } }
                    assertTrue(BOT in requireNotNull(published).full)
                    assertNull(state.value.error)
                } finally {
                    mounted.cancelAndJoin()
                }
            }
        }
    }

    @Test fun aShortPageFromBeforeRestoreCannotRepopulateHistoryOrCompleteIt() {
        val asked = CompletableDeferred<JsonObject>()
        val reply = CompletableDeferred<JsonElement>()
        val retry = CompletableDeferred<JsonObject>()
        withStore(query = {
            if (asked.complete(it)) reply.await()
            else { retry.complete(it); page(row(219)) }
        }) {
            loadHistory()
            val reading = requireNotNull(actions[historyKey(BOT)])
            assertEquals(300L, asked.await().getValue("beforeSeq").jsonPrimitive.long)

            assertTrue(applyMirrorBatch(listOf(hello(220))))
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 1)), MirrorEvent.EntryChanged(row(220))))
            refresh()
            reply.complete(page(row(210, rev = 290)))
            reading.join()

            val (seqs, complete) = mirrorHistory()
            assertEquals(Triple(listOf(220L), false, null), Triple(seqs, complete, state.value.historyEnd[BOT]))
            assertTrue(reading.isCancelled)
            assertNull(state.value.error)

            loadHistory()
            requireNotNull(actions[historyKey(BOT)]).join()
            assertEquals(220L, retry.await().before())
            assertEquals(listOf(219L, 220L) to true, mirrorHistory())
            assertEquals(HistoryEnd.Complete, state.value.historyEnd[BOT])
        }
    }

    @Test fun ordinaryHelloKeepsTheInFlightPageAndFullPagesKeepPaging() {
        val asked = CompletableDeferred<Unit>()
        val reply = CompletableDeferred<JsonElement>()
        val cursors = mutableListOf<Long>()
        withStore(query = {
            cursors += it.before()
            if (asked.complete(Unit)) reply.await() else page(row(199))
        }) {
            loadHistory()
            val reading = requireNotNull(actions[historyKey(BOT)])
            asked.await()
            loadHistory()
            assertSame(reading, actions[historyKey(BOT)])
            assertFalse(applyMirrorBatch(listOf(hello(301))))
            reply.complete(page(*(200L..299L).map { row(it) }.toTypedArray()))
            reading.join()

            assertEquals(listOf(300L), cursors)
            assertEquals((200L..300L).toList() to false, mirrorHistory())
            assertNull(state.value.historyEnd[BOT])
            loadHistory()
            requireNotNull(actions[historyKey(BOT)]).join()
            assertEquals(listOf(300L, 200L), cursors)
            assertEquals((199L..300L).toList() to true, mirrorHistory())
            assertEquals(HistoryEnd.Complete, state.value.historyEnd[BOT])
        }
    }

    @Test fun cancellingASuspendedPageReleasesTheKeyWithoutMarkingHistoryComplete() {
        val asked = CompletableDeferred<Unit>()
        val reply = CompletableDeferred<JsonElement>()
        withStore(query = { if (asked.complete(Unit)) reply.await() else page(row(299)) }) {
            loadHistory()
            val reading = requireNotNull(actions[historyKey(BOT)])
            asked.await()
            reading.cancelAndJoin()
            reply.complete(page(row(298)))
            assertEquals(listOf(300L) to false, mirrorHistory())
            assertNull(state.value.historyEnd[BOT])
            assertNull(state.value.error)

            loadHistory()
            requireNotNull(actions[historyKey(BOT)]).join()
            assertEquals(listOf(299L, 300L) to true, mirrorHistory())
        }
    }

    @Test fun approvalJumpRetriesFromTheRestoredCursor() {
        val asked = CompletableDeferred<Unit>()
        val reply = CompletableDeferred<JsonElement>()
        val cursors = mutableListOf<Long>()
        val approval = row(219).copy(kind = "permission")
        val task = waitingFor(approval)
        withStore(query = {
            cursors += it.before()
            if (asked.complete(Unit)) reply.await() else page(approval)
        }) {
            val request = startJump(task)
            val reading = requireNotNull(actions[historyKey(BOT)])
            asked.await()

            assertTrue(applyMirrorBatch(listOf(hello(220))))
            reply.complete(page(row(210, rev = 290)))
            yield()
            assertEquals(listOf(300L), cursors)
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 1, work = listOf(task))),
                MirrorEvent.EntryChanged(row(220))))
            refresh()
            reading.join()

            assertSame(request, state.value.cardRequest)
            assertEquals(listOf(300L, 220L), cursors)
            assertEquals(BOT, state.value.selectedBot)
            assertEquals(approval, state.value.requestedCard(request))
            assertEquals(listOf(219L, 220L) to true, mirrorHistory())
            assertNull(state.value.error)
            assertTrue(takeCardRequest(request, found = true))
            assertNull(state.value.cardRequest)
        }
    }

    @Test fun cancellingAnApprovalJumpDoesNotRetryIt() {
        val asked = CompletableDeferred<Unit>()
        val reply = CompletableDeferred<JsonElement>()
        var calls = 0
        val task = waitingFor(row(299))
        withStore(query = { calls++; asked.complete(Unit); reply.await() }) {
            startJump(task)
            val reading = requireNotNull(actions[historyKey(BOT)])
            asked.await()

            reading.cancelAndJoin()
            assertNull(state.value.cardRequest)
            assertFalse(historyKey(BOT) in state.value.busy)
            assertEquals(1, calls)
            assertEquals(listOf(300L) to false, mirrorHistory())
            assertNull(state.value.error)
        }
    }

    @Test fun cancellingAnApprovalJumpDuringRestoreDoesNotRetryIt() {
        val asked = CompletableDeferred<Unit>()
        val reply = CompletableDeferred<JsonElement>()
        var calls = 0
        withStore(query = { calls++; asked.complete(Unit); reply.await() }) {
            startJump(waitingFor(row(299)))
            val reading = requireNotNull(actions[historyKey(BOT)])
            asked.await()

            assertTrue(applyMirrorBatch(listOf(hello(220))))
            reading.cancelAndJoin()
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 1)), MirrorEvent.EntryChanged(row(220))))
            refresh()
            assertNull(state.value.cardRequest)
            assertFalse(historyKey(BOT) in state.value.busy)
            assertEquals(1, calls)
            assertEquals(listOf(220L) to false, mirrorHistory())
            assertNull(state.value.error)
        }
    }

    @Test fun aMissingApprovalStopsAtTheEndOfTheRestoredHistory() {
        val asked = CompletableDeferred<Unit>()
        val reply = CompletableDeferred<JsonElement>()
        var calls = 0
        val task = waitingFor(row(299))
        withStore(query = { calls++; if (asked.complete(Unit)) reply.await() else page() }) {
            startJump(task)
            val reading = requireNotNull(actions[historyKey(BOT)])
            asked.await()

            assertTrue(applyMirrorBatch(listOf(hello(220))))
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 1)), MirrorEvent.EntryChanged(row(220))))
            refresh()
            reply.complete(page(row(210, rev = 290)))
            reading.join()
            assertNull(state.value.cardRequest)
            assertEquals(HistoryEnd.Complete, state.value.historyEnd[BOT])
            assertEquals(2, calls)
            assertNull(state.value.error)
        }
    }

    @Test fun aFailedApprovalLookupClearsTheRequestAndShowsItsError() {
        val asked = CompletableDeferred<Unit>()
        val reply = CompletableDeferred<JsonElement>()
        var calls = 0
        val task = waitingFor(row(299))
        withStore(query = { calls++; asked.complete(Unit); reply.await() }) {
            startJump(task)
            val reading = requireNotNull(actions[historyKey(BOT)])
            asked.await()

            reply.completeExceptionally(IOException("History unavailable"))
            reading.join()
            assertNull(state.value.cardRequest)
            assertEquals("History unavailable", state.value.error)
            assertEquals(1, calls)
        }
    }

    @Test fun aSecondTapOnTheSameApprovalSurvivesTheOldJump() {
        val cursors = mutableListOf<Long>()
        val asked = CompletableDeferred<Unit>()
        val reply = CompletableDeferred<JsonElement>()
        val approval = row(219).copy(kind = "permission")
        val task = waitingFor(approval)
        withStore(query = {
            cursors += it.before()
            if (asked.complete(Unit)) reply.await() else page(approval)
        }) {
            val first = startJump(task)
            val old = requireNotNull(actions[historyKey(BOT)])
            asked.await()
            assertTrue(applyMirrorBatch(listOf(hello(220))))

            openCard(BOT, task)
            val next = requireNotNull(state.value.cardRequest)
            assertTrue(first !== next)
            reply.complete(page(row(210, rev = 290)))
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 1, work = listOf(task))),
                MirrorEvent.EntryChanged(row(220))))
            refresh()
            old.join()

            assertSame(next, state.value.cardRequest)
            assertEquals(listOf(300L), cursors)
            pageToCard(next)
            actions[historyKey(BOT)]?.join()
            assertEquals(listOf(300L, 220L), cursors)
            assertEquals(approval, state.value.requestedCard(next))
            assertFalse(takeCardRequest(first, found = true))
            assertTrue(takeCardRequest(next, found = true))
        }
    }

    @Test fun aRestoreInterruptedJumpCannotTakeOverAnotherChat() {
        val asked = CompletableDeferred<Unit>()
        val reply = CompletableDeferred<JsonElement>()
        var calls = 0
        val otherApproval = row(219).copy(botId = "other", kind = "permission")
        withStore(query = { calls++; asked.complete(Unit); reply.await() }) {
            val first = startJump(waitingFor(row(299)))
            val old = requireNotNull(actions[historyKey(BOT)])
            asked.await()
            assertTrue(applyMirrorBatch(listOf(hello(220))))
            applyMirrorBatch(listOf(MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 1)),
                MirrorEvent.BotChanged(Bot("other", "Other", rev = 2)), MirrorEvent.EntryChanged(otherApproval)))
            openCard("other", waitingFor(otherApproval))
            val next = requireNotNull(state.value.cardRequest)
            refresh()
            reply.complete(page(row(210, rev = 290)))
            old.join()

            assertEquals(1, calls)
            assertEquals("other", state.value.selectedBot)
            assertFalse(takeCardRequest(first, found = false))
            assertSame(next, state.value.cardRequest)
            assertEquals(otherApproval, state.value.requestedCard(next))
        }
    }

    private fun AppStore.startJump(task: WorkTask): CardRequest {
        openCard(BOT, task)
        return requireNotNull(state.value.cardRequest).also { pageToCard(it) }
    }

    private suspend fun AppStore.mirrorHistory(): Pair<List<Long>, Boolean> = withContext(Dispatchers.IO) {
        val mirror = requireNotNull(database)
        mirror.snapshot(residency()).entries.map { it.seq } to mirror.historyComplete(BOT)
    }

    private fun withStore(
        query: suspend (JsonObject) -> JsonElement, head: Long = 300, chatOpen: Boolean = true, test: suspend AppStore.() -> Unit,
    ) = runBlocking {
        withContext(Dispatchers.Main) {
            val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as Application
            val local = LocalStore(app, "history-test-" + UUID.randomUUID())
            val computer = Computer("AAAAAAAAAAAAAAAAAAAAAA", "Computer", "")
            val parent = Job()
            val store = AppStore(app, local, computer, local.contextId, 0, parent, {}, {}, historyQuery = { query(it) })
            try {
                withTimeout(10_000) {
                    store.open()
                    store.applyMirrorBatch(listOf(hello(head), MirrorEvent.BotChanged(Bot(BOT, "Bot", rev = 1)),
                        MirrorEvent.EntryChanged(row(head))))
                    if (chatOpen) store.openBot(BOT)
                    store.refresh()
                    store.test()
                }
            } finally {
                store.retire(unregister = false)
                parent.cancel()
                withContext(Dispatchers.IO) { local.directory.deleteRecursively() }
            }
        }
    }

    private suspend fun <T> AppStore.withHistoryStream(
        head: Long, count: Int, onSubscribe: suspend (Long) -> Unit = {}, hostId: String = "same-host", link: LinkState.Ready? = null,
        test: suspend (Channel<JsonObject>) -> T,
    ): T = coroutineScope {
        val events = Channel<JsonObject>(Channel.UNLIMITED)
        val stream = launch {
            consumeEvents(link) { since -> flow { onSubscribe(since); emitAll(events.receiveAsFlow()) } }
        }
        try {
            events.send(buildJsonObject { put("type", "hello"); put("hostId", hostId); put("rev", head); put("catchUp", count) })
            test(events)
        } finally {
            stream.cancelAndJoin()
        }
    }

    private fun workEvent(task: WorkTask, rev: Long) = buildJsonObject {
        put("type", "bot")
        put("bot", WireJson.encodeToJsonElement(Bot(BOT, "Bot", rev = rev, work = listOf(task))))
    }

    private fun hello(rev: Long) = MirrorEvent.Hello("same-host", rev, JsonObject(emptyMap()), null)
    private fun JsonObject.before() = getValue("beforeSeq").jsonPrimitive.long
    private fun row(seq: Long, rev: Long = seq) = Entry("e-$seq", seq, BOT, rev = rev, kind = "user")
    private fun waitingFor(entry: Entry) = WorkTask("task", status = WorkStatus.NeedsYou, card = TaskCard(entry.id))
    private fun page(vararg rows: Entry) = buildJsonObject { put("entries", WireJson.encodeToJsonElement(rows.toList())) }

    private companion object {
        const val BOT = "bot"
    }
}
