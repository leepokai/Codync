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
}
