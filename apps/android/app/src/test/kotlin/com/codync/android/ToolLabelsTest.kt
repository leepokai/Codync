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
        // An approval card's whole arguments, and none when its command says it all.
        assertEquals(listOf("body" to "all of it"), data("""{"input":{"body":"cut…"},"arguments":{"body":"all of it"}}""").toolParams)
        assertNull(data("""{"input":{"command":"ls"},"arguments":{}}""").toolParams)
    }

    @Test fun symbolsFollowTheAppsFeatures() {
        assertEquals("workflow", toolSymbol("workflow"))
        assertEquals("codync.network", toolSymbol("network"))
        assertEquals("bot", toolSymbol("bot"))
        assertEquals("checklist", toolSymbol("task"))
        assertEquals("point.3.connected.trianglepath.dotted", toolSymbol("somethingNew"))
    }

    @Test fun aRemoteToolNamesItsComputer() {
        val read = data("""{"title":"mcp__remote__remote_bash","tool":{"server":"remote","name":"remote_bash","title":"Remote · Remote bash",
            "icon":"mcp"},"input":{"computer":" vps ","command":"ls"}}""")
        assertEquals("vps", read.remoteComputer)
        // Another server's tool with a `computer` argument, or a remote tool without one, names none.
        assertNull(data("""{"tool":{"server":"github","name":"remote_bash","title":"x","icon":"mcp"},"input":{"computer":"vps"}}""").remoteComputer)
        assertNull(data("""{"tool":{"server":"remote","name":"remote_computers","title":"x","icon":"mcp"},"input":{}}""").remoteComputer)
        assertNull(data("""{"title":"Read","input":{"computer":"vps"}}""").remoteComputer)
    }
}
