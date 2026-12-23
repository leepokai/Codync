package com.codync.android.screenshots

import com.codync.android.LinkPage
import org.junit.Test

/** The computers, and what's on them: network, voice, agents, connectors and skills. */
class ComputerScreensTest : Screens() {
    @Test fun computers() = screen(2400, twist = { tell(SCREEN) }) { page(LinkPage.Computers) }
    @Test fun `computer-menu`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini") }
    @Test fun `computer-color`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini"); tap("Color") }
    @Test fun `computer-rename`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini"); tap("Rename…") }
    @Test fun `computer-remove`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini"); tap("Remove") }
    @Test fun network() = screen(1500) { page(LinkPage.Computers); tap("Network") }
    @Test fun `network-agents`() = screen(2100, twist = { answer("networkView", NETWORK) }) { page(LinkPage.Computers); tap("Network"); tap("Older sessions: 1") }
    @Test fun `mcp-access`() = screen(1500) { page(LinkPage.Computers); tap("MCP access") }
    @Test fun `voice-provider`() = screen(1000, twist = { answer("voiceStatus", VOICES); answer("voiceModels", VOICE_MODELS) }) {
        page(LinkPage.Computers); reach("Voice chat"); tap("Voice chat"); tap("Engine: On device"); tap("OpenAI")
    }
    @Test fun `voice-settings`() = screen(1500) { page(LinkPage.Computers); tap("Voice chat") }

    @Test fun extensions() = screen { page(LinkPage.Extensions) }
    @Test fun `extensions-notices`() = screen(1200, twist = {
        tell("""{"agentSetups": [${setup("running")}, ${setup("running", "codex")}, ${setup("running", "")}]}""")
        tell("gemini", """{"node": "missing"}""")
        send("""{"type": "agentSetups", "setups": [${setup("failed")}, ${setup("needsInput", "codex")}, ${setup("done", "")}]}""")
    }) { page(LinkPage.Extensions) }
    @Test fun `extensions-logins`() = screen(2400) { page(LinkPage.Extensions); tap("Login profiles") }
    @Test fun `extensions-connectors`() = screen(1200) { page(LinkPage.Extensions); tap("Connectors") }
    @Test fun `extensions-more`() = screen(twist = { answer("marketConnectors", MARKET) }) { page(LinkPage.Extensions); tap("Connectors") }
    @Test fun `extensions-skills`() = screen { page(LinkPage.Extensions); tap("Skills") }
    @Test fun `extensions-search`() = screen { page(LinkPage.Extensions); type("post") }
    @Test fun `agent-install`() = screen { page(LinkPage.Extensions); tap("Gemini CLI") }
    @Test fun agent() = screen { page(LinkPage.Extensions); tap("Claude Code") }
    @Test fun `agent-logins`() = screen { page(LinkPage.Extensions); tap("Claude Code"); tap("Login profiles") }
    @Test fun `agent-keys`() = screen(twist = {
        tell("codex", """{"signedIn": false}""")
        answer("agentAuth", """{"signedIn": false, "detail": "Not signed in.", "methods": [{"id": "browser", "name": "Sign in with ChatGPT", "kind": "agent"},
            {"id": "key", "name": "Use an API key", "kind": "envVar", "link": "https://example.com/keys", "vars": [{"name": "OPENAI_API_KEY", "label": "API key"}]}]}""")
    }) { page(LinkPage.Extensions); tap("Codex"); tap("Use an API key") }
    @Test fun `login-keys`() = screen { page(LinkPage.Extensions); tap("Login profiles"); tap("Edit keys") }
    @Test fun connector() = screen { page(LinkPage.Extensions); tap("Connectors"); tap("GitHub") }
    @Test fun `connector-market`() = screen { page(LinkPage.Extensions); tap("Connectors"); reach("Linear"); tap("Linear") }
    @Test fun `connector-setup`() = screen(twist = { answer("marketConnectors", MARKET) }) {
        page(LinkPage.Extensions); tap("Connectors"); tap("Calendar"); tap("Connect")
    }
    @Test fun `connector-custom`() = screen { page(LinkPage.Extensions); tap("Connectors"); tap("Custom connector") }
    @Test fun skill() = screen { page(LinkPage.Extensions); tap("Skills"); tap("webapp-testing") }
    @Test fun `skill-new`() = screen { page(LinkPage.Extensions); tap("Skills"); tap("Your own skill") }
    @Test fun installed() = screen { page(LinkPage.Extensions); tap("4 installed") }
    @Test fun `installed-connector`() = screen { page(LinkPage.Extensions); tap("4 installed"); tap("Postgres") }
    @Test fun credentials() = screen(1200) { page(LinkPage.Extensions); tap("Credentials") }
    @Test fun credential() = screen { page(LinkPage.Extensions); tap("Credentials"); tap("Postgres") }

    private fun setup(state: String, agent: String = "gemini") =
        """{"backend": "$agent", "step": "${if (agent.isEmpty()) "node" else "install"}", "term": "term-$agent", "command": "", "state": "$state"}"""

    private companion object {
        const val NETWORK = """{"joined": false, "assistants": true, "assistantsAvailable": true, "sessionWakes": {"on": true, "at": 12}, "sessions": [
            {"address": "pace-web", "title": "Fix the chart's empty weeks", "kind": "claude-code", "registry": "claude-acp", "tier": "turn", "state": "working", "runs": true},
            {"address": "release-notes", "kind": "codex", "registry": "codex-acp", "tier": "push", "state": "idle", "runs": true},
            {"address": "old-build", "title": "Speed up the build", "kind": "codex", "registry": "codex-acp", "state": "offline", "older": true}],
            "cloudAssistants": [{"clientId": "client-1", "address": "chatgpt", "label": "ChatGPT", "domain": "chatgpt.com", "unread": 2},
                {"clientId": "client-2", "address": "claude", "label": "Claude", "domain": "claude.ai"}],
            "accessRules": [{"kind": "cloud", "rows": [{"from": "cloud:client-1", "to": "scout", "toLabel": "Scout", "label": "chatgpt@cloud", "access": "auto"},
                {"from": "cloud:*", "to": "*", "access": "ask", "default": true, "defaultLevel": "ask"}]},
                {"kind": "session", "rows": [{"from": "session:*", "to": "*", "access": "auto", "default": true, "defaultLevel": "ask"}]},
                {"kind": "local", "access": "allow", "defaultLevel": "allow", "detail": "Your own threads and bots on this computer."}]}"""
        const val SCREEN = """{"screen": {"enabled": true, "connected": true, "platform": "macos", "capture": true, "input": false, "permissionApp": "Codync Screen",
            "capabilities": [{"feature": "computerUse", "level": "partial", "reason": "accessibility"}, {"feature": "remoteScreen", "level": "full"}],
            "displays": [{"id": 1, "name": "Built-in Retina Display", "width": 3024, "height": 1964, "main": true}]}}"""
        const val MARKET = """{"nextCursor": "2", "items": [{"name": "com.example/calendar", "title": "Calendar", "description": "Read and plan your week", "website": "https://calendar.example.com", "options": [
            {"id": "npm", "kind": "npm", "label": "npm · @example/calendar", "inputs": [{"name": "CALENDAR_KEY", "description": "From your calendar's settings", "secret": true, "required": true}]},
            {"id": "remote", "kind": "remote", "label": "Remote · mcp.example.com", "inputs": []}]}]}"""
        const val VOICES = """{"providers": [{"provider": "openai", "configured": true, "server": ""}, {"provider": "gemini", "configured": true}]}"""
        const val VOICE_MODELS = """{"models": ["gpt-realtime-2.1"], "transcribe": ["gpt-transcribe"], "speech": ["gpt-4o-mini-tts"],
            "defaults": {"realtime": "gpt-realtime-2.1", "transcribe": "gpt-transcribe", "speech": "gpt-4o-mini-tts"}}"""
    }
}
