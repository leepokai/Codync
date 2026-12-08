package com.codync.android

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ToolLabelsTest {
    private fun data(json: String): JsonObject = Json.parseToJsonElement(json).jsonObject

    @Test fun readsTheHostsLabel() {
        val d = data("""{"title":"mcp__github__create_pull_request","tool":{"server":"github","name":"create_pull_request",
            "title":"GitHub · Create pull request","icon":"mcp","site":"github.com"}}""")
        assertEquals(ToolLabel("github", "create_pull_request", "GitHub · Create pull request", "mcp", "github.com"), d.toolLabel)
        assertNull(data("""{"title":"Read src/main.rs"}""").toolLabel)
    }

    @Test fun argumentsReadAsRows() {
        val d = data("""{"input":{"title":"Fix login","draft":true,"labels":["a","b"],"token":"••••"}}""")
        assertEquals(listOf("title" to "Fix login", "draft" to "true", "labels" to "[\"a\",\"b\"]", "token" to "••••"), d.toolParams)
        assertNull(data("""{"input":{}}""").toolParams)
        assertNull(data("{}").toolParams)
    }

    @Test fun symbolsFollowTheAppsFeatures() {
        assertEquals("workflow", toolSymbol("workflow"))
        assertEquals("codync.network", toolSymbol("network"))
        assertEquals("bot", toolSymbol("bot"))
        assertEquals("checklist", toolSymbol("task"))
        assertEquals("point.3.connected.trianglepath.dotted", toolSymbol("somethingNew"))
    }
}
