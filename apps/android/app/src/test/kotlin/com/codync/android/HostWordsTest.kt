package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Entry
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

/** The computer writes some of what a chat shows: that reads in the app's language, what a bot or a person wrote as it is. */
class HostWordsTest {
    private val tr = { words: String -> "<$words>" }

    private fun entry(kind: String, data: String) = Entry("e", 1, "b", 1, kind, 1, Json.parseToJsonElement(data).jsonObject)

    @Test fun `a choice card of the computer's own is translated up to its blank line, a bot's not at all`() {
        val question = "Open a plan thread for “Login”?\\n\\nIt fails on Safari."
        val plan = entry("notice", """{"decision":true,"question":"$question","choices":["Open plan thread"],"ours":true}""")
        assertEquals("<Open a plan thread for “Login”?>\n\nIt fails on Safari.", plan.decisionQuestion(tr))
        assertEquals("<Open plan thread>", plan.decisionChoice("Open plan thread", tr))
        val bots = entry("notice", """{"decision":true,"question":"$question","choices":["Open plan thread"]}""")
        assertEquals("Open a plan thread for “Login”?\n\nIt fails on Safari.", bots.decisionQuestion(tr))
        assertEquals("Open plan thread", bots.decisionChoice("Open plan thread", tr))
    }

    @Test fun `a message the computer left in the user's place is translated, what someone wrote stays`() {
        assertEquals("<Connected GitHub.>", entry("user", """{"text":"Connected GitHub.","ours":true}""").sentText(tr))
        assertEquals("Connected GitHub.", entry("user", """{"text":"Connected GitHub."}""").sentText(tr))
    }

    @Test fun `the list says who wrote the last message in the app's language`() {
        val chinese = { words: String -> if (words == "You: {text}") "你：{text}" else words }
        assertEquals("你：Fix {text}", Bot("b", lastMessage = "You: Fix {text}", lastMine = true).lastLine(chinese))
        assertEquals("a bot's own words", "You: hi", Bot("b", lastMessage = "You: hi").lastLine(chinese))
        assertEquals(null, Bot("b").lastLine(chinese))
    }
}
