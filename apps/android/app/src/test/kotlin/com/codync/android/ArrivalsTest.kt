package com.codync.android

import com.codync.android.core.Entry
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** iOS `ConversationUpdateTests`, desktop `arrivals.test.ts`: which new rows pop in. */
class ArrivalsTest {
    private fun rows(vararg ids: String) = ids.map { ArrivingRow(it, it.startsWith("user-")) }

    @Test fun `rows there before the list opened stay still`() {
        val arrivals = Arrivals()
        arrivals.update(emptyList(), following = true, opened = false)
        arrivals.update(rows("a", "user-1"), following = true, opened = false)
        arrivals.update(rows("a", "user-1"), following = true, opened = true)
        assertFalse(arrivals.isFresh("a"))
        assertFalse(arrivals.isFresh("user-1"))
    }

    @Test fun `the first message of an empty chat pops in`() {
        val arrivals = Arrivals()
        arrivals.update(emptyList(), following = true, opened = true)
        arrivals.update(rows("user-1"), following = true, opened = true)
        assertTrue(arrivals.isFresh("user-1"))
    }

    @Test fun `a message sent at the end pops in`() {
        val arrivals = Arrivals()
        arrivals.update(rows("a"), following = true, opened = true)
        arrivals.update(rows("a", "user-1"), following = true, opened = true)
        assertTrue(arrivals.isFresh("user-1"))
    }

    @Test fun `a message sent while scrolled up pops in too`() {
        val arrivals = Arrivals()
        arrivals.update(rows("a", "b"), following = false, opened = true)
        arrivals.update(rows("a", "b", "user-1"), following = false, opened = true)
        assertTrue(arrivals.isFresh("user-1"))
    }

    @Test fun `scrolled up, a reply or earlier messages loading above stay still`() {
        val arrivals = Arrivals()
        arrivals.update(rows("a", "b"), following = false, opened = true)
        arrivals.update(rows("user-0", "a", "b", "reply"), following = false, opened = true)
        assertFalse(arrivals.isFresh("user-0"))
        assertFalse(arrivals.isFresh("reply"))
    }

    @Test fun `rows loading above while following stay still`() {
        val arrivals = Arrivals()
        arrivals.update(rows("a"), following = true, opened = true)
        arrivals.update(rows("x", "y", "a"), following = true, opened = true)
        assertFalse(arrivals.isFresh("x"))
    }

    @Test fun `the computer's copy of a sent message keeps its row and pops in only once`() {
        val arrivals = Arrivals()
        arrivals.update(rows("a"), following = true, opened = true)
        arrivals.update(rows("a", "user-1"), following = true, opened = true)
        arrivals.played("user-1")
        arrivals.update(rows("a", "user-1"), following = true, opened = true)
        assertEquals(false, arrivals.isFresh("user-1"))
    }

    @Test fun `a new own message as the newest row is a send`() {
        val arrivals = Arrivals()
        arrivals.update(rows("a"), following = false, opened = true)
        assertTrue(arrivals.sent(rows("a", "user-1"), opened = true))
        assertFalse(arrivals.sent(rows("a", "reply"), opened = true))
        assertFalse(arrivals.sent(rows("a", "user-1"), opened = false))
    }

    @Test fun `the computer's copy keeping the row, or the newest row taken away, is no send`() {
        val arrivals = Arrivals()
        arrivals.update(rows("a", "user-0", "user-1"), following = false, opened = true)
        assertFalse(arrivals.sent(rows("a", "user-0", "user-1"), opened = true))
        assertFalse(arrivals.sent(rows("a", "user-0"), opened = true))
    }

    @Test fun `a brief the computer told a thread is not the reader's own`() {
        fun message(data: String) = ChatItem.Message("e1", Entry("e1", 1, "thread-1", 1, "user", data = Json.parseToJsonElement(data).jsonObject), true)
        assertFalse(message("""{"text":"Pick it up again","from":"host"}""").mine)
        assertTrue(message("""{"text":"Also the tests"}""").mine)
    }
}
