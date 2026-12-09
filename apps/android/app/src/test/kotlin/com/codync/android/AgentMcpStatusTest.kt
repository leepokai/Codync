package com.codync.android

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class AgentMcpStatusTest {
    @Test fun readsGroupsAndStatesAndKeepsAnUnknownStateAsNotChecked() {
        val body = Json.parseToJsonElement("""{"supported":true,"checkedAt":5,"servers":[
            {"name":"claude.ai Slack","group":"account","state":"needsAuth","detail":"mcp.slack.com"},
            {"name":"cloudflare","group":"shared","state":"failed","detail":"","reason":"timeout"},
            {"name":"odd","group":"shared","state":"later"},{"name":" ","group":"shared","state":"connected"}]}""").jsonObject
        val status = McpStatus.parse(body)
        assertEquals(listOf("claude.ai Slack"), status.account.map { it.name })
        assertEquals(listOf(McpState.Failed, McpState.Unchecked), status.shared.map { it.state })
        assertEquals("timeout", status.shared.first().reason)
    }

    @Test fun anUnsupportedAgentAnswersNoServers() {
        assertFalse(McpStatus.parse(Json.parseToJsonElement("""{"supported":false,"checkedAt":0,"servers":[]}""").jsonObject).supported)
    }
}
