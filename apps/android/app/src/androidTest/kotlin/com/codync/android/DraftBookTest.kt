package com.codync.android

import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.*
import org.junit.After
import org.junit.Assert.*
import org.junit.Test
import java.io.File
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
}
