package com.codync.android

import com.codync.android.core.Entry
import java.io.IOException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StoredMessageReaderTest {
    private fun entry(id: String) = Entry(id, 1, "bot", 1, "agent")

    @Test
    fun `a second open takes over from the first`() = runBlocking {
        val first = CompletableDeferred<String>()
        val second = CompletableDeferred<String>()
        val errors = mutableListOf<Exception>()
        val reader = StoredMessageReader(
            scope = this,
            read = { entry -> if (entry.id == "e1") first.await() else second.await() },
            onError = { errors += it },
        )

        val firstJob = reader.open(entry("e1"))
        val secondJob = reader.open(entry("e2"))
        firstJob.join()

        assertTrue(firstJob.isCancelled)
        assertNull(reader.text.value)

        second.complete("newer")
        secondJob.join()

        assertEquals("newer", reader.text.value)
        assertTrue(errors.isEmpty())
    }

    @Test
    fun `a read that fails reports it once and shows nothing`() = runBlocking {
        val errors = mutableListOf<Exception>()
        val reader = StoredMessageReader(
            scope = this,
            read = { throw IOException("gone") },
            onError = { errors += it },
        )

        reader.open(entry("e1")).join()

        assertEquals(1, errors.size)
        assertTrue(errors.single() is IOException)
        assertNull(reader.text.value)
    }

    @Test
    fun `closing drops a read in flight without reporting it`() = runBlocking {
        val pending = CompletableDeferred<String>()
        val errors = mutableListOf<Exception>()
        val reader = StoredMessageReader(scope = this, read = { pending.await() }, onError = { errors += it })

        val job = reader.open(entry("e1"))
        reader.close()
        pending.complete("late")
        job.join()

        assertTrue(job.isCancelled)
        assertNull(reader.text.value)
        assertTrue(errors.isEmpty())
    }

    @Test
    fun `dismissing drops the sheet and a read still in flight`() = runBlocking {
        val pending = CompletableDeferred<String>()
        val errors = mutableListOf<Exception>()
        val reader = StoredMessageReader(scope = this, read = { pending.await() }, onError = { errors += it })

        val job = reader.open(entry("e1"))
        reader.dismiss()
        pending.complete("late")
        job.join()

        assertNull(reader.text.value)
        assertTrue(errors.isEmpty())
    }

    @Test
    fun `a read that finishes after a newer open is never shown`() = runBlocking {
        val slow = CompletableDeferred<Unit>()
        val newer = CompletableDeferred<String>()
        val errors = mutableListOf<Exception>()
        val reader = StoredMessageReader(
            scope = this,
            read = { entry ->
                if (entry.id == "e1") {
                    withContext(NonCancellable) { slow.await() }
                    "older"
                } else {
                    newer.await()
                }
            },
            onError = { errors += it },
        )

        val olderJob = reader.open(entry("e1"))
        val newerJob = reader.open(entry("e2"))
        slow.complete(Unit)
        olderJob.join()

        assertNull(reader.text.value)

        newer.complete("newer")
        newerJob.join()

        assertEquals("newer", reader.text.value)
        assertTrue(errors.isEmpty())
    }

    @Test
    fun `a failure of a read that a newer open replaced is not reported`() = runBlocking {
        val gate = CompletableDeferred<Unit>()
        val errors = mutableListOf<Exception>()
        val reader = StoredMessageReader(
            scope = this,
            read = { entry ->
                if (entry.id == "e1") {
                    withContext(NonCancellable) { gate.await() }
                    throw IOException("stale")
                }
                "newer"
            },
            onError = { errors += it },
        )

        val older = reader.open(entry("e1"))
        val newer = reader.open(entry("e2"))
        gate.complete(Unit)
        older.join()
        newer.join()

        assertEquals("newer", reader.text.value)
        assertTrue(errors.isEmpty())
    }
}
