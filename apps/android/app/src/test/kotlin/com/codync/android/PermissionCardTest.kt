package com.codync.android

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test

class PermissionCardTest {
    private fun option(id: String, name: String?, kind: String, scope: String? = null) = JsonObject(
        buildMap {
            put("optionId", JsonPrimitive(id))
            put("name", name?.let(::JsonPrimitive) ?: JsonNull)
            put("kind", JsonPrimitive(kind))
            scope?.let { put("scope", JsonPrimitive(it)) }
        }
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

    @Test fun `a card asked again after a host restart points to its new card`() {
        val expired = { again: Boolean ->
            JsonObject(mapOf("status" to JsonPrimitive("expired"), "askedAgain" to JsonPrimitive(again)))
        }
        assertEquals("«Asked again below»", permissionOutcomeLabel(expired(true), tr))
        assertEquals("«Expired — the agent moved on»", permissionOutcomeLabel(expired(false), tr))
    }

    @Test fun `scoped options read in Codync words`() {
        val scoped = listOf(
            option("session", "", "allow_always", "session"),
            option("project", "", "allow_always", "project"),
            option("global", "", "allow_always", "global"),
        )
        assertEquals(
            listOf("«Allow for this session»", "«Always allow in this project»", "«Always allow in all projects»"),
            scoped.map { permissionOptionLabel(it, tr) },
        )
        val data = JsonObject(
            mapOf("status" to JsonPrimitive("answered"), "selected" to JsonPrimitive("project"), "options" to JsonArray(scoped))
        )
        assertEquals("«Always allowed in this project»", permissionOutcomeLabel(data, tr))
        assertEquals("Allow this tool (this session)", permissionOptionLabel(option("tool", "Allow this tool (this session)", "allow_always", "session"), tr))
    }
}
