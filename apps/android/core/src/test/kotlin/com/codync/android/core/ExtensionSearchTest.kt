package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Test

/** What the Extensions tab's search finds; CodyncUI's `ExtensionSearchTests` checks the same. */
class ExtensionSearchTest {
    @Test fun theSearchFindsTheAgentsMarketplaceListsByName() {
        val agents = listOf(AgentBackend("claude", "Claude Code", available = true), AgentBackend("codex", "Codex", curated = true),
            // Neither on the computer nor in the catalog: Marketplace doesn't list it, so the search doesn't either.
            AgentBackend("code-x", "Code X"))
        fun found(query: String) = agents.marketAgents(query).map { it.id }
        assertEquals(listOf("claude", "codex"), found("CODE"))
        assertEquals(listOf("claude"), found("claude"))
        assertEquals(emptyList<String>(), found("gemini"))
        assertEquals(2, found("").size)
    }

    @Test fun theSearchFindsSkillsByNameOrDescription() {
        val skills = listOf(MarketSkill("pdf", "pdf", "Read and fill in forms"), MarketSkill("brand", "Brand", "Colors and type"))
        fun found(query: String) = skills.matching(query).map { it.source }
        assertEquals(listOf("pdf"), found("PDF"))
        assertEquals(listOf("brand"), found("colors"))
        assertEquals(emptyList<String>(), found("spreadsheet"))
        assertEquals(2, found("").size)
    }

    @Test fun anAgentSaysWhereItStandsAndAFailedInstallOnlyUntilItIsThere() {
        val agent = AgentBackend("pi", "Pi", curated = true)
        fun install(state: AgentSetup.State) = AgentSetup("pi", "install", "term", state = state)
        assertEquals("Not installed", agent.marketStatus(null))
        assertEquals("Installing…", agent.marketStatus(install(AgentSetup.State.Running)))
        assertEquals("Couldn't install", agent.marketStatus(install(AgentSetup.State.Failed)))
        assertEquals("Installed", agent.copy(installed = true).marketStatus(install(AgentSetup.State.Failed)))
        assertEquals("Needs Node.js", agent.copy(installed = true, node = "missing").marketStatus(null))
        assertEquals("Not signed in", agent.copy(installed = true, signedIn = false).marketStatus(null))
        assertEquals("Sets up on first use", agent.copy(curated = false).marketStatus(null))
    }
}
