package com.codync.android

import com.codync.android.core.Entry
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class AskingThreadTest {
    /** iOS `aChatAndAThreadAskingInARowAreNamedApart`. */
    @Test fun `a chat and a thread of one bot asking in a row are named apart`() {
        val entries = listOf("a" to null, "a" to null, "a" to "t1", "a" to "t1", "a" to "t2", "b" to null).mapIndexed { index, (author, thread) ->
            val from = thread?.let { ""","fromThread":{"taskId":"$it","title":"Fix login","botId":"$author"}""" }.orEmpty()
            val data = """{"text":"Is it safe?","final":true,"author":"$author"$from}"""
            Entry("e$index", index.toLong(), "c", index.toLong(), "agent", 1, Json.parseToJsonElement(data).jsonObject)
        }
        assertEquals(listOf(true, false, true, false, true, true), chatItems(entries, emptyList()).filterIsInstance<ChatItem.Message>().map { it.groupStart })
    }
}
