package com.codync.android.screenshots

import com.codync.android.LinkPage
import com.codync.android.openScreen
import com.codync.android.refreshPlugins
import org.junit.Test

/** The computers, and what's on them: browsers, network, voice, agents, connectors and skills. */
class ComputerScreensTest : Screens() {
    @Test fun computers() = screen(2400, twist = { tell(SCREEN) }) { page(LinkPage.Computers) }
    @Test fun `computer-menu`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini") }
    @Test fun `computer-color`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini"); tap("Color") }
    @Test fun `computer-rename`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini"); tap("Rename…") }
    @Test fun `computer-remove`() = screen { page(LinkPage.Computers); reach("Mac mini"); hold("Mac mini"); tap("Remove") }
    @Test fun extensions() = screen { tap("tab-more") }
    /** The computer not shown has the run that waits: the badge's dot says so, and its menu says which. */
    @Test fun `extensions-elsewhere`() = screen { elsewhere() }
    @Test fun `extensions-menu`() = screen { elsewhere(); tap("Computer: Mac mini, MacBook Pro: Needs you") }
    @Test fun `extensions-search`() = screen { tap("tab-more"); keyboard(); type("release") }
    @Test fun `extensions-wide`() = screen(800, TABLET) { tap("tab-more") }
    @Test fun browsers() = screen { tap("tab-more"); tap("Browser") }
    @Test fun network() = screen(1500) { tap("tab-more"); tap("Network") }
    /** A rule each for a computer, a bot here and a bot there that are gone, after one that names somebody. */
    @Test fun `network-rules`() = screen(1200, twist = { answer("networkView", RULES) }) { tap("tab-more"); tap("Network") }
    @Test fun `network-agents`() = screen(2100, twist = { answer("networkView", NETWORK) }) { tap("tab-more"); tap("Network"); tap("Older sessions: 1") }
    @Test fun `screen-off`() = screen(twist = { tell(SCREEN.replace("\"capture\": true", "\"capture\": false")) }) { look() }
    @Test fun `screen-failed`() = screen(twist = { control() }) { look() }
    @Test fun `screen-keys`() = screen(twist = { control() }) { look(); tap("Keyboard") }
    @Test fun `screen-watching`() = screen(twist = { control(""", "agentBot": "relay"""") }) { look(watching = "relay") }
    @Test fun `mcp-access`() = screen(1500) { page(LinkPage.Computers); reach("MCP access"); tap("MCP access") }
    @Test fun `voice-provider`() = screen(1000, twist = { answer("voiceStatus", VOICES); answer("voiceModels", VOICE_MODELS) }) {
        page(LinkPage.Computers); reach("Voice chat"); tap("Voice chat"); tap("Engine: On device"); tap("OpenAI")
    }
    @Test fun `voice-search`() = screen(1000, twist = { answer("voiceStatus", VOICES); answer("voiceModels", VOICE_MODELS) }) {
        page(LinkPage.Computers); reach("Voice chat"); tap("Voice chat"); tap("Engine: On device"); tap("Gemini")
    }
    @Test fun `voice-settings`() = screen(1500) { page(LinkPage.Computers); tap("Voice chat") }

    @Test fun marketplace() = screen { page(LinkPage.Marketplace) }
    @Test fun `marketplace-notices`() = screen(1400, twist = {
        tell("""{"agentSetups": [${setup("running")}, ${setup("running", "codex")}, ${setup("running", "")}]}""")
        tell("gemini", """{"node": "missing"}""")
        send("""{"type": "agentSetups", "setups": [${setup("failed")}, ${setup("needsInput", "codex")}, ${setup("done", "")}]}""")
    }) { page(LinkPage.Marketplace) }
    @Test fun `marketplace-logins`() = screen(2700) { page(LinkPage.Marketplace); tap("Login profiles") }
    @Test fun `marketplace-connectors`() = screen(1200) { page(LinkPage.Marketplace); tap("Connectors") }
    @Test fun `marketplace-more`() = screen(twist = { answer("marketConnectors", MARKET) }) { page(LinkPage.Marketplace); tap("Connectors") }
    @Test fun `marketplace-skills`() = screen { page(LinkPage.Marketplace); tap("Skills") }
    @Test fun `marketplace-search`() = screen { page(LinkPage.Marketplace); type("post") }
    @Test fun `marketplace-none`() = screen { page(LinkPage.Marketplace); type("zzz") }
    @Test fun `marketplace-wide`() = screen(800, TABLET) { page(LinkPage.Marketplace) }
    @Test fun `agent-install`() = screen { page(LinkPage.Marketplace); tap("Gemini CLI") }
    @Test fun `agent-installing`() = screen(twist = { tell("""{"agentSetups": [${setup("running")}]}""") }) {
        page(LinkPage.Marketplace); tap("Gemini CLI"); tap("Show")
    }
    @Test fun `agent-sign-in`() = screen(twist = {
        tell("codex", """{"signedIn": false}""")
        answer("agentAuth", """{"signedIn": false, "methods": [{"id": "device", "name": "Sign in with a code", "kind": "terminal"}]}""")
        answer("agentSetup", """{"term": "term-codex"}""")
    }) { page(LinkPage.Marketplace); tap("Codex"); tap("Sign in with a code") }
    @Test fun agent() = screen { page(LinkPage.Marketplace); tap("Claude Code") }
    @Test fun `agent-logins`() = screen { page(LinkPage.Marketplace); tap("Claude Code"); tap("Login profiles") }
    @Test fun `agent-keys`() = screen(twist = {
        tell("codex", """{"signedIn": false}""")
        answer("agentAuth", """{"signedIn": false, "detail": "Not signed in.", "methods": [{"id": "browser", "name": "Sign in with ChatGPT", "kind": "agent"},
            {"id": "key", "name": "Use an API key", "kind": "envVar", "link": "https://example.com/keys", "vars": [{"name": "OPENAI_API_KEY", "label": "API key"}]}]}""")
    }) { page(LinkPage.Marketplace); tap("Codex"); tap("Use an API key") }
    @Test fun `login-keys`() = screen { page(LinkPage.Marketplace); tap("Login profiles"); tap("Edit keys") }
    @Test fun `login-shell`() = screen(twist = { answer("loginShellVariables", """{"names": ["ANTHROPIC_API_KEY", "GITHUB_TOKEN"]}""") }) {
        page(LinkPage.Marketplace); tap("Login profiles"); tap("Edit keys"); tap("Import from login shell"); tap("GITHUB_TOKEN")
    }
    @Test fun `agent-brings`() = screen(1600, twist = { answer("agentGear", GEAR) }) {
        page(LinkPage.Marketplace); tap("Claude Code"); tap("Login profiles"); reach("Skills"); tap("Skills")
    }
    @Test fun connector() = screen { page(LinkPage.Marketplace); tap("Connectors"); tap("GitHub") }
    @Test fun `connector-market`() = screen { page(LinkPage.Marketplace); tap("Connectors"); reach("Linear"); tap("Linear") }
    @Test fun `connector-setup`() = screen(twist = { answer("marketConnectors", MARKET) }) {
        page(LinkPage.Marketplace); tap("Connectors"); tap("Calendar"); tap("Connect")
    }
    @Test fun `connector-failed`() = screen(twist = { answer("marketConnectors", MARKET); refuse("installConnector", "Calendar didn't answer.") }) {
        page(LinkPage.Marketplace); tap("Connectors"); tap("Calendar"); tap("Connect"); type("key"); tap("Connect")
    }
    @Test fun `connector-custom`() = screen { page(LinkPage.Marketplace); tap("Connectors"); tap("Custom connector") }
    @Test fun `connector-url`() = screen { page(LinkPage.Marketplace); tap("Connectors"); tap("Custom connector"); tap("URL") }
    @Test fun `connector-config`() = screen { page(LinkPage.Marketplace); tap("Connectors"); tap("Custom connector"); tap("Config") }
    @Test fun skill() = screen { page(LinkPage.Marketplace); tap("Skills"); tap("webapp-testing") }
    @Test fun `skill-new`() = screen { page(LinkPage.Marketplace); tap("Skills"); tap("Your own skill") }
    @Test fun installed() = screen { page(LinkPage.Marketplace); tap("4 installed") }
    @Test fun `installed-connector`() = screen(1000) { page(LinkPage.Marketplace); tap("4 installed"); tap("Postgres") }
    @Test fun `installed-empty`() = screen {
        page(LinkPage.Marketplace); tap("4 installed")
        computers[0].run { answer("connectors", NOTHING); answer("skills", NOTHING) }
        accounts.store(computers[0].id)?.refreshPlugins()
        settle()
    }
    @Test fun credentials() = screen(1500, twist = {
        answer("credentialLogins", """{"items": [{"id": "login-1", "site": "races.example.com", "username": "sam"}, {"id": "login-2", "site": "maps.example.com"}]}""")
    }) { page(LinkPage.Marketplace); tap("Credentials") }
    @Test fun credential() = screen { page(LinkPage.Marketplace); tap("Credentials"); tap("Postgres") }

    private fun StoryApp.elsewhere() {
        tap("tab-more")
        tap("Computer: MacBook Pro")
        tap("Mac mini")
    }

    /** The computer's screen, which its helper can't send. */
    private fun StoryApp.look(watching: String? = null) {
        accounts.store(computers[0].id)?.openScreen(watching)
        settle()
    }

    /** A computer whose screen can be used, and what [more] it says of it. */
    private fun StoryComputer.control(more: String = "") {
        val screen = SCREEN.replace("\"input\": false", "\"input\": true$more")
        tell(screen)
        answer("screenTakeover", screen.removePrefix("{\"screen\": ").removeSuffix("}"))
        refuse("screenPrepare", "Codync Screen isn't running.")
    }

    private fun setup(state: String, agent: String = "gemini") =
        """{"backend": "$agent", "step": "${if (agent.isEmpty()) "node" else "install"}", "term": "term-$agent", "command": "", "state": "$state"}"""

    private companion object {
        const val NOTHING = """{"items": []}"""
        const val GEAR = """{"skills": [{"name": "webapp-testing", "description": "Opens a web app and checks what it shows", "detail": "~/.claude/skills"},
            {"name": "changelog", "description": "", "detail": "~/.claude/skills/changelog"}], "connectors": [], "rules": [{"name": "CLAUDE.md", "description": "", "detail": "~/.claude/CLAUDE.md"}],
            "plugins": [{"name": "notes", "description": "Keeps notes beside the code", "detail": ""}]}"""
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
        const val RULES = """{"joined": true, "networks": [{"id": "home", "name": "home", "role": "owner", "defaultAccess": "auto",
            "computers": [{"name": "macbook-pro", "role": "owner", "me": true, "online": true, "agents": [{"id": "scout", "name": "Scout"}]},
                {"name": "build-box", "role": "member", "online": true, "agents": [{"id": "builder", "name": "Builder"}]}],
            "rules": [{"fromComputer": "build-box", "fromAgent": "builder", "toAgent": "scout", "access": "allow"},
                {"fromComputer": "workshop-laptop", "access": "allow", "missing": "fromComputer"},
                {"fromComputer": "build-box", "toAgent": "reviewer", "access": "ask", "missing": "toAgent"},
                {"fromComputer": "build-box", "fromAgent": "lead", "access": "deny", "missing": "fromAgent"}]}],
            "accessRules": [{"kind": "computer", "network": "home", "defaultAccess": "auto", "defaultLevel": "auto", "rows": []}]}"""
        const val MARKET = """{"nextCursor": "2", "items": [{"name": "com.example/calendar", "title": "Calendar", "description": "Read and plan your week", "website": "https://calendar.example.com", "options": [
            {"id": "npm", "kind": "npm", "label": "npm · @example/calendar", "inputs": [{"name": "CALENDAR_KEY", "description": "From your calendar's settings", "secret": true, "required": true}]},
            {"id": "remote", "kind": "remote", "label": "Remote · mcp.example.com", "inputs": []}]}]}"""
        const val VOICES = """{"providers": [{"provider": "openai", "configured": true, "server": ""}, {"provider": "gemini", "configured": true}], "googleSearch": true}"""
        const val VOICE_MODELS = """{"models": ["gpt-realtime-2.1"], "transcribe": ["gpt-transcribe"], "speech": ["gpt-4o-mini-tts"],
            "defaults": {"realtime": "gpt-realtime-2.1", "transcribe": "gpt-transcribe", "speech": "gpt-4o-mini-tts"}}"""
    }
}
