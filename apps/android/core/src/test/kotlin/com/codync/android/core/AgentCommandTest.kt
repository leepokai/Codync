package com.codync.android.core

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Test

class AgentCommandTest {
    private val json = Json { ignoreUnknownKeys = true }

    @Test fun `an agent's skill is marked, and an older host's commands are not skills`() {
        val commands = json.decodeFromString<List<AgentCommand>>(
            """[{"name":"tidy","description":"Tidy up","skill":true},{"name":"compact","description":"Compact"}]""")
        assertEquals(listOf(AgentCommand("tidy", "Tidy up", skill = true), AgentCommand("compact", "Compact")), commands)
    }

    @Test fun `the source comes from the host, else from the skill mark`() {
        val commands = json.decodeFromString<List<AgentCommand>>(
            """[{"name":"compact"},{"name":"tidy","skill":true},{"name":"eli5:eli5","skill":true,"source":"plugin"},""" +
                """{"name":"mcp:github:x","source":"mcp"},{"name":"old","skill":true,"source":"someday"}]""")
        assertEquals(listOf(CommandSource.Command, CommandSource.Skill, CommandSource.Plugin, CommandSource.Mcp, CommandSource.Skill),
            commands.map { it.source })
    }
}
