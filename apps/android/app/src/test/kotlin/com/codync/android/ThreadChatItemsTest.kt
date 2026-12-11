package com.codync.android

import com.codync.android.core.Computer
import com.codync.android.core.Entry
import com.codync.android.core.PendingSend
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import org.junit.Assert.assertEquals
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
