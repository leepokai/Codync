package com.codync.android

import androidx.compose.ui.graphics.Color
import kotlinx.serialization.json.JsonArray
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
        assertEquals("«Expired — the agent moved on»", permissionOutcomeLabel(expired(false), tr))
    }

    @Test fun `only a remoteGrant action card is another computer's bot asking to use this one`() {
        assertEquals(true, JsonObject(mapOf("actionKind" to JsonPrimitive("remoteGrant"))).isGrantRequest)
        assertEquals(false, JsonObject(mapOf("actionKind" to JsonPrimitive("devServer"))).isGrantRequest)
        assertEquals(false, JsonObject(mapOf("action" to JsonPrimitive("a1"))).isGrantRequest)
    }
}
