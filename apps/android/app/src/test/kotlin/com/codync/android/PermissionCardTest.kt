package com.codync.android

import androidx.compose.ui.graphics.Color
import com.codync.android.core.Entry
import com.codync.android.design.AppLanguage
import com.codync.android.design.translate
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test

class PermissionCardTest {
    private fun option(id: String, name: String?, kind: String) = JsonObject(
        mapOf(
            "optionId" to JsonPrimitive(id),
            "name" to (name?.let(::JsonPrimitive) ?: JsonNull),
            "kind" to JsonPrimitive(kind),
        )
    )

    private val options = listOf(
        option("once", "Yes", "allow_once"),
        option("session", " Always allow `create_issue` ", "allow_always"),
        option("forever", "Always allow for all sessions", "allow_always"),
        option("deny", "No", "reject_once"),
        option("never", "   ", "reject_always"),
        option("missing", null, "allow_once"),
    )

    private fun answered(selected: String) = JsonObject(
        mapOf("status" to JsonPrimitive("answered"), "selected" to JsonPrimitive(selected), "options" to JsonArray(options))
    )

    private val tr = { s: String -> "«$s»" }

    @Test fun `options read as the agent named them, a blank name falls back to its kind`() {
        assertEquals(
            listOf("Yes", "Always allow `create_issue`", "Always allow for all sessions", "No", "«Never»", "«Allow once»"),
            options.map { permissionOptionLabel(it, tr) },
        )
    }

    @Test fun `a settled card shows the chosen option's name`() {
        assertEquals("Always allow `create_issue`", permissionOutcomeLabel(answered("session"), tr))
        assertEquals("Yes", permissionOutcomeLabel(answered("once"), tr))
        assertEquals("«Never allowed»", permissionOutcomeLabel(answered("never"), tr))
        assertEquals("«Allowed once»", permissionOutcomeLabel(answered("missing"), tr))
        assertEquals("«Answered»", permissionOutcomeLabel(answered("gone"), tr))
    }

    @Test fun `a network card reads in the app's words`() {
        val conversation = option("conversation", "As named", "allow_conversation")
        assertEquals("«Allow for this conversation»", permissionOptionLabel(conversation, tr))
        val card = JsonObject(answered("conversation") + mapOf("options" to JsonArray(listOf(conversation)),
            "network" to JsonObject(mapOf("host" to JsonPrimitive("a.com"), "bot" to JsonPrimitive("Shop")))))
        assertEquals("«Allowed for this conversation»", permissionOutcomeLabel(card, tr))
        assertEquals("a.com" to "Shop", card.networkRequest)
        assertEquals(null, answered("once").networkRequest)
    }

    @Test fun `a card's title shows unless it only says the command again`() {
        val card = { title: String, command: String? ->
            JsonObject(mapOf("title" to JsonPrimitive(title), "command" to (command?.let(::JsonPrimitive) ?: JsonNull)))
        }
        assertEquals("ls -la", card("`ls -la`", null).ownTitle)
        assertEquals(null, card("`ls -la`", "ls -la").ownTitle)
        assertEquals("List the folder", card("List the folder", "ls -la").ownTitle)
    }

    @Test fun `a request's own text shows without its fence, and not when it is empty`() {
        assertEquals("ls", requestDetail("```sh\nls\n```"))
        assertEquals("Needs the network", requestDetail(" Needs the network "))
        assertEquals(null, requestDetail("```json\n{}\n```"))
        assertEquals(null, requestDetail(null))
    }

    @Test fun `a request's own text that is the agent's note shows once`() {
        fun text(detail: String, kind: String) = JsonObject(mapOf("detail" to JsonPrimitive(detail),
            "summary" to JsonObject(mapOf("kind" to JsonPrimitive(kind), "text" to JsonPrimitive("Run the tests"))))).requestText
        assertEquals(null, text("Run the tests", "note"))
        assertEquals("It needs the network", text("It needs the network", "note"))
        assertEquals("Run the tests", text("Run the tests", "code"))
    }

    @Test fun `a change shows every line, in its color`() {
        val lines = (1..120).joinToString("\n") { "+line $it" } + "\n-gone\n same"
        val patch = coloredPatch(lines + "\n", Color.Green, Color.Red)
        assertEquals(lines, patch.text)
        assertEquals(120, patch.spanStyles.count { it.item.color == Color.Green })
        assertEquals(1, patch.spanStyles.count { it.item.color == Color.Red })
    }

    @Test fun `a card asked again after a host restart points to its new card`() {
        val expired = { again: Boolean ->
            JsonObject(mapOf("status" to JsonPrimitive("expired"), "askedAgain" to JsonPrimitive(again)))
        }
        assertEquals("«Asked again below»", permissionOutcomeLabel(expired(true), tr))
        assertEquals("«Expired»", permissionOutcomeLabel(expired(false), tr))
    }

    @Test fun `only what lasts between computers is asked with Allow and Decline alone`() {
        assertEquals(true, JsonObject(mapOf("actionKind" to JsonPrimitive("groupJoin"))).isGrantRequest)
        assertEquals(true, JsonObject(mapOf("actionKind" to JsonPrimitive("remoteGrant"))).isGrantRequest)
        assertEquals(false, JsonObject(mapOf("actionKind" to JsonPrimitive("devServer"))).isGrantRequest)
        assertEquals(false, JsonObject(mapOf("action" to JsonPrimitive("a1"))).isGrantRequest)
    }

    private fun request(n: Int, selected: String = "once", more: Map<String, String?> = emptyMap(), data: Map<String, JsonElement> = emptyMap()) =
        Entry(id = "p$n", seq = n.toLong(), botId = "b", rev = 1, kind = "permission", createdAt = n.toLong(),
            data = JsonObject(answered(selected) + ("command" to JsonPrimitive("npm test")) + more.mapValues { JsonPrimitive(it.value) } + data))

    @Test fun `only neighbouring settled requests fold`() {
        val reply = Entry(id = "a", seq = 3, botId = "b", rev = 1, kind = "agent", createdAt = 3, data = JsonObject(mapOf("text" to JsonPrimitive("Done"), "final" to JsonPrimitive(true))))
        val items = chatItems(listOf(request(1), request(2, "deny"), reply, request(4), request(5, more = mapOf("status" to "pending"))), emptyList())
        assertEquals(listOf(listOf("p1", "p2")), items.filterIsInstance<ChatItem.Requests>().map { run -> run.entries.map { it.id } })
        assertEquals(listOf("a", "p4", "p5"), items.takeLast(3).map { it.id })
    }

    @Test fun `a run says how many ran and what stands out`() {
        val words = { entries: List<Entry> -> requestRunWords(entries) { it }.let { (title, ends) -> listOf(title) + ends.map { it.first } } }
        val failed = mapOf("failed" to JsonPrimitive(true))
        assertEquals(listOf("Ran 2 commands"), words(listOf(request(1), request(2))))
        assertEquals(listOf("Ran 2 commands", "1 failed", "2 denied"), words(listOf(request(1), request(2, data = failed), request(3, "deny"), request(4, "never"))))
        assertEquals(listOf("Ran 1 command", "1 denied"), words(listOf(request(1), request(2, "deny"))))
        assertEquals(listOf("Used 2 tools"), words(listOf(request(1), request(2, more = mapOf("command" to null)))))
        assertEquals(listOf("2 tool requests", "1 cancelled", "1 expired"),
            words(listOf(request(1, more = mapOf("status" to "expired")), request(2, more = mapOf("status" to "cancelled")))))
    }

    @Test fun `a request says what it did, and stands out only when it isn't allowed once and done`() {
        val summary = { kind: String, text: String -> mapOf("summary" to JsonObject(mapOf("kind" to JsonPrimitive(kind), "text" to JsonPrimitive(text)))) }
        val words = { data: Map<String, JsonElement> -> requestWords(request(1, data = data).data, tr) }
        assertEquals(RequestWords("Run the tests"), words(summary("note", "Run the tests")))
        assertEquals(RequestWords("«Edit notes.md»"), words(summary("phrase", "Edit notes.md")))
        // Through the real translation: a sentence with this few words of Codync's own is still translated.
        val phrases = mapOf("Edit {file}" to "编辑 {file}", "Read {page}" to "读取 {page}", "Delete {file}" to "删除 {file}")
        val inChinese = { text: String ->
            requestWords(request(1, data = summary("phrase", text)).data) { translate(it, AppLanguage.Zh, true, phrases) }.name
        }
        assertEquals(listOf("编辑 notes.md", "读取 docs.example.com", "删除 notes.md"),
            listOf("Edit notes.md", "Read docs.example.com", "Delete notes.md").map(inChinese))
        assertEquals(RequestWords("npm test", literal = true), words(summary("code", "npm test")))
        assertEquals(RequestWords("ls -la", literal = true), words(mapOf("title" to JsonPrimitive("`ls -la`"))))
        assertEquals(RequestWords("Read memory", "memory"), words(mapOf("title" to JsonPrimitive("memory-read_memory: read_memory"))))
        assertEquals(null, request(1).data.requestState)
        assertEquals(RequestState.Failed, request(1, data = mapOf("failed" to JsonPrimitive(true))).data.requestState)
        assertEquals(RequestState.Always, request(1, "session").data.requestState)
        assertEquals(RequestState.Denied, request(1, "deny").data.requestState)
    }

    @Test fun `an opened request says how far its answer reaches`() {
        assertEquals("«Allowed»", requestEnding(answered("once"), tr))
        assertEquals("«Denied»", requestEnding(answered("deny"), tr))
        assertEquals("Always allow `create_issue`", requestEnding(answered("session"), tr))
    }
}
