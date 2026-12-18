package com.codync.android

import android.app.Application
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import org.junit.After
import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.io.IOException
import java.util.Base64
import java.util.UUID

class DraftBookTest {
    private val root = File(InstrumentationRegistry.getInstrumentation().targetContext.noBackupFilesDir,
        "draft-test-" + UUID.randomUUID()).apply { mkdirs() }
    private val computer = "AAAAAAAAAAAAAAAAAAAAAA"
    @After fun cleanup() { root.deleteRecursively() }

    @Test fun reopeningRestoresEachChatWithoutCrossingAccountsOrComputers() {
        val file = File(root, "outgoing/file").apply { requireNotNull(parentFile).mkdirs(); writeText("saved attachment") }
        val main = ComposerDraft("bot", text = "Unsent main chat", files = listOf(OutgoingFile(file.path, "file.txt", file.length())))
        val other = ComposerDraft("other", text = "Unsent elsewhere")
        DraftBook(root, computer).save(listOf(main, other))
        assertEquals(listOf(main, other), DraftBook(root, computer).read())
        // A book saved with thread drafts keeps each chat's own.
        File(root, "drafts-$computer.json").writeText("""[{"botId":"bot","threadId":"root","text":"Aside","nonce":"${other.nonce}"},
            {"botId":"bot","threadId":null,"text":"Main","nonce":"${main.nonce}"}]""")
        assertEquals(listOf("Main"), DraftBook(root, computer).read().map { it.text })
        assertTrue(DraftBook(root, "BBBBBBBBBBBBBBBBBBBBBB").read().isEmpty())
        val otherAccount = File(root, "other-account").apply { mkdirs() }
        assertTrue(DraftBook(otherAccount, computer).read().isEmpty())
        assertTrue(file.exists())
    }

    @Test fun aCrashAfterPendingCommitCannotRestoreAnotherSendForTheSameDraft() {
        val draft = ComposerDraft("bot", text = "Send once")
        val book = DraftBook(root, computer)
        book.save(listOf(draft))
        assertTrue(book.recover(setOf(draft.nonce)).isEmpty())
        assertTrue(DraftBook(root, computer).read().isEmpty())
        book.save(listOf(draft))
        assertEquals(listOf(draft), book.recover(setOf("another")))
    }

    @Test fun aThreadDraftFromBeforeQueuedEditTrackingStillOpensNormally() {
        val draft = ComposerDraft(threadDraftKey("bot", "task"), text = "Older draft")
        File(root, "drafts-$computer.json").writeText(
            """[{"botId":"${draft.botId}","text":"Older draft","nonce":"${draft.nonce}"}]""",
        )
        assertEquals(listOf(draft), DraftBook(root, computer).read())
    }

    @Test fun aLegacyRepairedComposerRequiresAcknowledgementButNeverForgetsIt() {
        val target = ThreadDraftTarget(computer, "host", "bot", "task", "thread")
        val draft = ComposerDraft(target.draftKey, "An older repair", threadRecalls = listOf(ThreadDraftRecall(target, "original", 3)),
            priorThreadSends = mapOf(UUID.randomUUID().toString() to "failed"), repairedThreadEdit = true)
        val record = WireJson.encodeToJsonElement(draft).jsonObject - "missingThreadEditFiles"
        File(root, "drafts-$computer.json").writeText("[${JsonObject(record)}]")
        val book = DraftBook(root, computer)
        assertEquals(draft.copy(missingThreadEditFiles = listOf(null)), book.recover(emptySet()).single())
        assertEquals(listOf(null), DraftBook(root, computer).read().single().missingThreadEditFiles)
        book.save(listOf(draft))
        assertEquals(listOf(draft), DraftBook(root, computer).recover(emptySet()))
    }

    @Test fun aRepairedComposerKeepsTheNameOfAnotherFileLostAtReopen() {
        val outgoing = AttachmentFiles.outgoingFolder(root).apply { mkdirs() }
        val kept = File(outgoing, "empty").apply { writeText("") }
        val lost = File(outgoing, "newly-missing").apply { writeText("text") }
        val target = ThreadDraftTarget(computer, "host", "bot", "task", "thread")
        val empty = OutgoingFile(kept.path, "empty.txt", kept.length())
        val local = OutgoingFile(lost.path, "notes.txt", lost.length())
        val draft = ComposerDraft(target.draftKey, "Another file went missing", files = listOf(empty, local),
            threadRecalls = listOf(ThreadDraftRecall(target, "original", 3)),
            priorThreadSends = mapOf(UUID.randomUUID().toString() to "failed"), repairedThreadEdit = true,
            missingThreadEditFiles = listOf("missing.txt"))
        DraftBook(root, computer).save(listOf(draft))
        lost.writeText("x")
        val reopened = DraftBook(root, computer)
        val repaired = draft.copy(files = listOf(empty), missingThreadEditFiles = listOf("missing.txt", "notes.txt"))
        assertEquals(listOf(repaired) to 1, reopened.withoutMissingFiles(reopened.recover(emptySet())))
        assertEquals(listOf(repaired) to 0, reopened.withoutMissingFiles(reopened.read()))
        assertTrue(kept.isFile)
    }

    @Test fun anAttemptReplacesOnlyTheComposerSnapshotItSent() {
        val book = DraftBook(root, computer)
        val original = ThreadDraftRecall(ThreadDraftTarget(computer, "host", "bot", "task", "thread"), "entry", 3)
        val draft = ComposerDraft(original.target.draftKey, text = "Send once", threadRecalls = listOf(original))
        val attempt = draft.asThreadAttempt(40)
        book.save(listOf(draft, attempt))
        assertEquals(listOf(attempt), DraftBook(root, computer).recover(emptySet()))

        val newer = draft.copy(text = "Keep typing")
        book.save(listOf(newer, attempt))
        val restored = DraftBook(root, computer).recover(emptySet())
        val composer = restored.first { it.botId == draft.botId }
        assertNotEquals(draft.nonce, composer.nonce)
        assertEquals(newer.copy(nonce = composer.nonce), composer)
        assertEquals(attempt, restored.last())
    }

    @Test fun recoveringAReplacementKeepsTheEarlierNonceAndTheIndependentDraft() {
        val book = DraftBook(root, computer)
        val target = ThreadDraftTarget(computer, "host", "bot", "task", "thread")
        val earlier = "00000000-0000-0000-0000-000000000001"
        val replacement = ComposerDraft(target.draftKey, text = "Edit", threadRecalls = listOf(ThreadDraftRecall(target, "entry", 3)),
            priorThreadSends = mapOf(earlier to "earlier-send")).asThreadAttempt(40)
        val composer = ComposerDraft(target.draftKey, text = "Keep typing")
        book.save(listOf(replacement, composer))
        assertEquals(listOf(replacement, composer), DraftBook(root, computer).recover(setOf(earlier, replacement.nonce)))
    }

    @Test fun aDraftFileWhoseCopyIsGoneIsLeftOutAndCounted() {
        val outgoing = File(root, "outgoing").apply { mkdirs() }
        val kept = File(outgoing, "kept").apply { writeText("a") }
        val gone = File(outgoing, "gone").apply { writeText("b") }
        val book = DraftBook(root, computer)
        val text = ComposerDraft("bot", text = "Look", files = listOf(OutgoingFile(kept.path, "a.png", 1), OutgoingFile(gone.path, "b.png", 1)))
        val onlyFile = ComposerDraft("other", files = listOf(OutgoingFile(gone.path, "b.png", 1)))
        book.save(listOf(text, onlyFile))
        gone.delete()
        val (restored, lost) = book.withoutMissingFiles(book.read())
        assertEquals(2, lost)
        assertEquals(listOf(text.copy(files = text.files.take(1))), restored)
        assertEquals(restored, DraftBook(root, computer).read())
    }

    @Test fun rejectedOversizedOrForeignAttachmentWritesRetainThePreviousDraft() {
        val book = DraftBook(root, computer)
        val safe = ComposerDraft("bot", text = "Keep this")
        book.save(listOf(safe))
        for (invalid in listOf(safe.copy(text = "x".repeat(65537)),
            safe.copy(files = listOf(OutgoingFile(File(root, "identity").path, "private", 1))))) {
            try { book.save(listOf(invalid)); fail("Expected draft validation") }
            catch (_: IllegalArgumentException) { }
            assertEquals(listOf(safe), book.read())
        }
    }

    @Test fun clearingOneLaneKeepsOtherDraftsAndTheDraftCountIsBounded() {
        val book = DraftBook(root, computer)
        val drafts = (0 until 64).map { ComposerDraft("bot-$it", text = "Unsent $it") }
        book.save(drafts)
        try { book.save(drafts + ComposerDraft("overflow", text = "Unsent")); fail("Expected bounded drafts") }
        catch (_: IllegalArgumentException) { }
        assertEquals(drafts, book.read())
        book.save(drafts.drop(1))
        assertEquals(drafts.drop(1), book.read())
    }

    @Test fun movedRecallSharesTheOriginalBytesAfterReopeningWithoutTheUpload() = runBlocking {
        withContext(Dispatchers.Main) {
            val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as Application
            val local = LocalStore(app, "recall-snapshot-test-" + UUID.randomUUID())
            val original = ThreadDraftTarget(computer, "host", "bot", "task", "original-thread")
            val task = WorkTask(original.taskId, "Task", WorkStatus.Working, thread = original.threadId, talk = true)
            val replacement = task.copy(thread = "replacement", talk = false)
            val bytes = listOf(byteArrayOf(0, -1, 3), byteArrayOf(4, 5, 6), byteArrayOf(), byteArrayOf(7))
            val files = bytes.map { Attachment(UUID.randomUUID().toString(), "report.bin", it.size.toLong()) }
            val originals = files.map { OutgoingFile("", it.name, it.size, upload = it.id) }
            val sources = files.zip(bytes).associate { (file, content) -> file.id to content }
            val flaky = files.last().id
            val reads = mutableListOf<String>()
            var expired = false
            var changedUpload = false
            var capturing = true
            fun readUpload(request: JsonObject): JsonObject {
                assertEquals(original.threadId, request.text("botId"))
                assertNull(request["taskId"])
                assertEquals(JsonPrimitive(0), request["offset"])
                val upload = requireNotNull(request.text("uploadId"))
                reads += upload
                if (expired) throw HostError(404, "Unknown upload")
                if (capturing && upload == flaky) throw IOException("Temporary read failure")
                val content = if (changedUpload && upload == files.first().id) bytes[1] else sources.getValue(upload)
                return buildJsonObject { put("size", content.size); put("data", Base64.getEncoder().encodeToString(content)) }
            }
            try {
                val outgoing = withContext(Dispatchers.IO) {
                    File(AttachmentFiles.outgoingFolder(local.directory).apply { mkdirs() }, "notes").apply { writeText("editing") }
                }
                val composer = ComposerDraft(original.draftKey, "Keep typing", listOf(OutgoingFile(outgoing.path, "notes.txt", 7)))
                withRecallStore(app, local) {
                    val back = buildJsonObject {
                        put("text", "Original with files")
                        put("attachments", WireJson.encodeToJsonElement(files.reversed()))
                    }
                    val queued = Entry("entry", 3, original.threadId, 4, "user", data = JsonObject(back + mapOf(
                        "status" to JsonPrimitive("queued"), "attachments" to WireJson.encodeToJsonElement(files))))
                    val bot = Bot(original.botId, "Bot", work = listOf(task))
                    mutableState.update { it.copy(bots = listOf(bot), historyHostId = original.hostId,
                        historyStream = UUID.randomUUID(), threadEntries = mapOf(original.threadId to listOf(queued))) }
                    updateDraft(composer)
                    withContext(Dispatchers.IO) { attachments.cached(files.first().id).writeBytes(byteArrayOf(9, 9, 9)) }
                    val link = ThreadDraftLink(requireNotNull(state.value.threadRetrySync()), { true }) { method, _, body ->
                        val request = body().jsonObject
                        if (method == "readUpload") readUpload(request) else {
                            assertEquals("recallQueuedForEdit", method)
                            assertEquals(original.threadId, request.text("expectedThreadId"))
                            assertEquals(queued.id, request.text("entryId"))
                            mutableState.update { it.copy(bots = listOf(bot.copy(work = listOf(replacement))), threadEntries = emptyMap()) }
                            back
                        }
                    }
                    assertTrue(recallQueued(queued, composer.botId, original.botId, task.id, acceptedLink = { link }))
                    actions[queuedKey(queued)]?.join()
                    assertNull(state.value.error)
                    assertEquals(files.reversed().map { it.id }, reads)
                    assertEquals(composer, state.value.drafts[composer.botId])
                    assertNull(state.value.lastRecall)
                }
                capturing = false
                withRecallStore(app, local) {
                    val bot = Bot(original.botId, "Bot", work = listOf(replacement))
                    mutableState.update { it.copy(bots = listOf(bot), historyHostId = original.hostId, historyStream = UUID.randomUUID()) }
                    val scope = requireNotNull(state.value.movedThreadEditScope(bot.id, task.id, requireNotNull(replacement.thread)))
                    val kept = state.value.movedThreadEdits(scope).single()
                    assertEquals(original, kept.parkedThreadRecall?.target)
                    assertEquals(originals.reversed(), kept.files)
                    val link = ThreadDraftLink(scope.sync, { true }) { method, _, body ->
                        assertEquals("readUpload", method)
                        readUpload(body().jsonObject)
                    }
                    suspend fun share(file: OutgoingFile) {
                        var shared: File? = null
                        try {
                            shareMovedThreadEditFile(scope, kept.nonce, file.key, { link }) { shared = it }
                            assertArrayEquals(sources.getValue(file.key), withContext(Dispatchers.IO) { requireNotNull(shared).readBytes() })
                        } finally {
                            withContext(Dispatchers.IO) { shared?.parentFile?.deleteRecursively() }
                        }
                    }
                    expired = true
                    reads.clear()
                    for (file in originals.dropLast(1)) share(file)
                    assertTrue(reads.isEmpty())
                    val book = requireNotNull(draftBook)
                    val snapshot = withContext(Dispatchers.IO) {
                        requireNotNull(book.recallSnapshotFile(kept, originals.first())).apply { writeBytes(byteArrayOf(9, 9, 9)) }
                    }
                    val denied = runCatching {
                        shareMovedThreadEditFile(scope, kept.nonce, originals.first().key, { link }) { fail("Corrupt bytes were shared") }
                    }
                    assertTrue(denied.exceptionOrNull() is HostError)
                    var checks = 0
                    val stale = ThreadDraftLink(scope.sync, { checks++ == 0 }) { _, _, _ -> error("Snapshot export must not read the upload") }
                    val invalidated = runCatching {
                        shareMovedThreadEditFile(scope, kept.nonce, originals[1].key, { stale }) { fail("Stale link opened Share") }
                    }
                    assertTrue(invalidated.exceptionOrNull() is CancellationException)
                    expired = false
                    changedUpload = true
                    val mismatch = runCatching {
                        shareMovedThreadEditFile(scope, kept.nonce, originals.first().key, { link }) { fail("Replacement bytes were shared") }
                    }
                    assertTrue(mismatch.exceptionOrNull() is IOException)
                    changedUpload = false
                    share(originals.last())
                    share(originals.first())
                    assertEquals(listOf(originals.first().key, originals.first().key, flaky, originals.first().key), reads)
                    assertEquals(listOf(kept), state.value.movedThreadEdits(scope))
                    assertEquals(composer, state.value.drafts[composer.botId])
                    updateThreadReceipts { it.discardingMovedThreadEdit(scope, kept.nonce) }
                    draftWriter?.join()
                    withContext(Dispatchers.IO) {
                        assertEquals(listOf(composer), book.read())
                        assertFalse(snapshot.exists())
                        assertEquals("editing", outgoing.readText())
                    }
                }
            } finally {
                withContext(Dispatchers.IO) { local.directory.deleteRecursively() }
            }
        }
    }

    private suspend fun withRecallStore(app: Application, local: LocalStore, test: suspend AppStore.() -> Unit) {
        val parent = Job()
        val store = AppStore(app, local, Computer(computer, "Computer", ""), local.contextId, 0, parent, {}, {})
        try {
            withTimeout(10_000) { store.open(); store.test() }
        } finally {
            store.retire(unregister = false)
            parent.cancel()
        }
    }
}
