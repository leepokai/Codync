package com.codync.android

import com.codync.android.core.AgentBackend
import com.codync.android.core.LoginProfile
import com.codync.android.core.LoginProfileKind
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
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

    @Test fun apiKeyProfilesCountAsSignedInAndRemovedProfilesFallBackToDefault() {
        val backend = AgentBackend(
            id = "claude",
            name = "Claude Code",
            signedIn = false,
            loginProfiles = listOf(
                LoginProfile(id = "work", name = "Work", signedIn = true, kind = LoginProfileKind.Account),
                LoginProfile(id = "out", name = "Out", signedIn = false, kind = LoginProfileKind.Account),
                LoginProfile(id = "key", name = "Team key", signedIn = false, kind = LoginProfileKind.ApiKey),
            ),
        )
        assertFalse(backend.agentMcp)
        assertFalse(backend.signedInOn(""))
        assertTrue(backend.signedInOn("work"))
        assertFalse(backend.signedInOn("out"))
        assertTrue(backend.signedInOn("key"))
        assertEquals("work", backend.effectiveLoginProfile("work"))
        assertEquals("", backend.effectiveLoginProfile("deleted-id"))
    }
}
