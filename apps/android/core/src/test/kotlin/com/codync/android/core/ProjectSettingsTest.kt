package com.codync.android.core

import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

class ProjectSettingsTest {
    private fun bot(json: String) = HostClient.decode(Json.parseToJsonElement(json).jsonObject)

    private fun asking(project: String = "/code/app", state: String = "ask") =
        bot("""{"id":"b","name":"Scout","projectSettings":{"project":"$project","state":"$state","files":[]}}""")

    private fun offer(project: String? = "/code/app", answer: String? = null, kind: String = "notice") =
        Entry("e", 1, "b", rev = 1, kind = kind, data = buildJsonObject {
            put("text", "This project has its own agent settings.")
            project?.let { put("projectSettings", it) }
            answer?.let { put("projectSettingsAnswer", it) }
        })

    @Test fun `a bot reads its project's agent settings`() {
        val settings = requireNotNull(bot("""{"id":"b","name":"Scout","projectSettings":{"project":"/code/app","state":"on","files":[
            {"path":"CLAUDE.md","agent":"claude","status":"linked"},
            {"path":"AGENTS.md","agent":"codex","status":"layered","at":".codex/AGENTS.md"},
            {"path":".mcp.json","agent":"claude","status":"linked","servers":[{"name":"memory","as":"project-memory"},{"name":"docs"}]},
            {"path":".codex/config.toml","agent":"codex","status":"untrusted"},
            {"path":"GEMINI.md","agent":"gemini","status":"failed"}]}}""").projectSettings)
        assertEquals("/code/app", settings.project)
        assertTrue("on is the switch on", settings.on)
        assertEquals(listOf(ProjectSettingsFileStatus.Linked, ProjectSettingsFileStatus.Layered, ProjectSettingsFileStatus.Linked,
            ProjectSettingsFileStatus.Untrusted, ProjectSettingsFileStatus.Failed), settings.files.map { it.status })
        assertEquals(".codex/AGENTS.md", settings.files[1].at)
        val servers = requireNotNull(settings.files[2].servers)
        assertEquals("project-memory", servers[0].runsAs)
        assertTrue("a server under another name is renamed", servers[0].renamed)
        assertFalse("a server under its own name isn't", servers[1].renamed)
        assertEquals("Under the bot's own", settings.files[1].statusTitle)
        assertEquals("Codex doesn't trust this project yet", settings.files[3].statusTitle)
        assertNotNull("untrusted says how to fix it", settings.files[3].fix)
        assertEquals("Couldn't link it", settings.files[4].statusTitle)
        assertNull("linked has nothing to fix", settings.files[0].fix)
    }

    @Test fun `an older host sends none`() {
        assertNull(bot("""{"id":"b","name":"Scout"}""").projectSettings)
        assertNull(bot("""{"id":"b","name":"Scout","projectSettings":null}""").projectSettings)
    }

    @Test fun `values a newer host adds keep the bot`() {
        val settings = requireNotNull(bot("""{"id":"b","name":"Scout","projectSettings":{"project":"/code/app","state":"later",
            "files":[{"path":"GEMINI.md","agent":"gemini","status":"mirrored","extra":1}]}}""").projectSettings)
        assertEquals(ProjectSettingsState.Unknown, settings.state)
        assertFalse("an unknown state isn't on", settings.on)
        assertEquals(ProjectSettingsFileStatus.Unknown, settings.files.single().status)
        assertNull("an unknown status shows none", settings.files.single().statusTitle)
    }

    @Test fun `a bot keeps its settings through the mirror`() {
        val bot = asking()
        assertEquals(bot.projectSettings, HostClient.decode(WireJson.encodeToJsonElement(bot).jsonObject).projectSettings)
    }

    @Test fun `an unanswered offer asks while the bot asks about that project`() {
        assertEquals(ProjectSettingsOffer.Ask, projectSettingsOffer(offer(), asking()))
    }

    @Test fun `an offer the bot no longer asks about shows only its text`() {
        assertNull("answered in settings", projectSettingsOffer(offer(), asking(state = "on")))
        assertNull("turned off in settings", projectSettingsOffer(offer(), asking(state = "off")))
        assertNull("another default project", projectSettingsOffer(offer(), asking(project = "/code/other")))
        assertNull("no project settings now", projectSettingsOffer(offer(), bot("""{"id":"b","name":"Scout"}""")))
        assertNull("bot unknown", projectSettingsOffer(offer(), null))
    }

    @Test fun `an answered offer shows its answer`() {
        assertEquals(ProjectSettingsOffer.Using, projectSettingsOffer(offer(answer = "on"), asking()))
        assertEquals(ProjectSettingsOffer.NotUsing, projectSettingsOffer(offer(answer = "off"), asking(state = "off")))
        assertEquals("Using the project's agent settings", ProjectSettingsOffer.Using.caption)
        assertEquals("Not using the project's agent settings", ProjectSettingsOffer.NotUsing.caption)
        assertNull("an answer this app doesn't know", projectSettingsOffer(offer(answer = "later"), asking()))
    }

    @Test fun `only an offer notice is an offer`() {
        assertNull(projectSettingsOffer(offer(project = null), asking()))
        assertNull(projectSettingsOffer(offer(kind = "agent"), asking()))
    }
}
