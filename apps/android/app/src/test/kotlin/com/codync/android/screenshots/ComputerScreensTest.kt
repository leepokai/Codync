package com.codync.android.screenshots

import com.codync.android.LinkPage
import org.junit.Test

/** The computers, and what's on them: network, voice, agents, connectors and skills. */
class ComputerScreensTest : Screens() {
    @Test fun computers() = screen(2100) { page(LinkPage.Computers) }
    @Test fun `computer-menu`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini") }
    @Test fun `computer-color`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini"); tap("Color") }
    @Test fun `computer-rename`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini"); tap("Rename…") }
    @Test fun `computer-remove`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini"); tap("Remove") }
    @Test fun network() = screen(1500) { page(LinkPage.Computers); tap("Network") }
    @Test fun `mcp-access`() = screen(1500) { page(LinkPage.Computers); tap("MCP access") }
    @Test fun `voice-provider`() = screen(1000, twist = { answer("voiceStatus", VOICES); answer("voiceModels", VOICE_MODELS) }) {
        page(LinkPage.Computers); reach("Voice chat"); tap("Voice chat"); tap("Engine: On device"); tap("OpenAI")
    }
    @Test fun `voice-settings`() = screen(1500) { page(LinkPage.Computers); tap("Voice chat") }

    @Test fun extensions() = screen { page(LinkPage.Extensions) }
    @Test fun `extensions-logins`() = screen(2400) { page(LinkPage.Extensions); tap("Login profiles") }
    @Test fun `extensions-connectors`() = screen(1200) { page(LinkPage.Extensions); tap("Connectors") }
    @Test fun `extensions-skills`() = screen { page(LinkPage.Extensions); tap("Skills") }
    @Test fun `extensions-search`() = screen { page(LinkPage.Extensions); type("post") }
    @Test fun `agent-install`() = screen { page(LinkPage.Extensions); tap("Gemini CLI") }
    @Test fun agent() = screen { page(LinkPage.Extensions); tap("Claude Code") }
    @Test fun `agent-logins`() = screen { page(LinkPage.Extensions); tap("Claude Code"); tap("Login profiles") }
    @Test fun `login-keys`() = screen { page(LinkPage.Extensions); tap("Login profiles"); tap("Edit keys") }
    @Test fun connector() = screen { page(LinkPage.Extensions); tap("Connectors"); tap("GitHub") }
    @Test fun `connector-market`() = screen { page(LinkPage.Extensions); tap("Connectors"); reach("Linear"); tap("Linear") }
    @Test fun `connector-custom`() = screen { page(LinkPage.Extensions); tap("Connectors"); tap("Custom connector") }
    @Test fun skill() = screen { page(LinkPage.Extensions); tap("Skills"); tap("webapp-testing") }
    @Test fun `skill-new`() = screen { page(LinkPage.Extensions); tap("Skills"); tap("Your own skill") }
    @Test fun installed() = screen { page(LinkPage.Extensions); tap("4 installed") }
    @Test fun `installed-connector`() = screen { page(LinkPage.Extensions); tap("4 installed"); tap("Postgres") }
    @Test fun credentials() = screen(1200) { page(LinkPage.Extensions); tap("Credentials") }
    @Test fun credential() = screen { page(LinkPage.Extensions); tap("Credentials"); tap("Postgres") }

    private companion object {
        const val VOICES = """{"providers": [{"provider": "openai", "configured": true, "server": ""}, {"provider": "gemini", "configured": true}]}"""
        const val VOICE_MODELS = """{"models": ["gpt-realtime-2.1"], "transcribe": ["gpt-transcribe"], "speech": ["gpt-4o-mini-tts"],
            "defaults": {"realtime": "gpt-realtime-2.1", "transcribe": "gpt-transcribe", "speech": "gpt-4o-mini-tts"}}"""
    }
}
