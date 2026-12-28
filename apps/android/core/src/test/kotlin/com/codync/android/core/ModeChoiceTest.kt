package com.codync.android.core

import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ModeChoiceTest {
    private val codex = AgentModels(emptyList(), modes = listOf(
        AgentMode("auto", "Auto review", "Only ask for actions detected as potentially unsafe"), AgentMode("read-only", "Read-only"),
        AgentMode("agent-full-access", "Full access")))
    private val plain = AgentModels(emptyList(), modes = listOf(AgentMode("ask", "Ask me", "You'll get an approval card."),
        AgentMode("approveAll", "Approve automatically", "Tool requests are approved automatically.")))

    private fun labels(mode: String?, catalog: AgentModels?) = ModeChoice.choices(mode, catalog).first.map { it.label }
    private fun selected(mode: String?, catalog: AgentModels?) = ModeChoice.choices(mode, catalog).second

    @Test fun newBotsStartInTheAgentsAutoMode() {
        val draft = BotDraft(name = "New")
        assertEquals("auto", draft.mode)
        assertEquals("auto", draft.body(null).getValue("mode").jsonPrimitive.content)
        assertFalse("permissions are the mode alone", "permission" in draft.body(null))
    }

    @Test fun theChoicesAreTheAgentsModesAsListed() {
        assertEquals(listOf("Auto review", "Read-only", "Full access"), labels("read-only", codex))
        val auto = selected("auto", codex)
        assertEquals("Auto review" to "Only ask for actions detected as potentially unsafe", auto.label to auto.note)
        assertFalse("the agent's own words stay untranslated", auto.codync)
        assertEquals("read-only", selected("read-only", codex).id)
    }

    @Test fun anAgentWithoutModesOffersCodyncsTwo() {
        assertEquals(listOf("Ask me", "Approve automatically"), labels("approveAll", plain))
        assertEquals("approveAll", selected("approveAll", plain).id)
        assertTrue(plain.modes.orEmpty().all { mode -> ModeChoice.choices(mode.id, plain).second.codync })
        // No mode, or Auto the agent lacks: it asks.
        assertEquals("ask", selected(null, plain).id)
        assertEquals("ask", selected("auto", plain).id)
        assertTrue(selected("auto", plain).listed)
    }

    @Test fun aBotNeverShowsAsMoreCarefulThanItIs() {
        // Without a mode, on a list without Ask me: an unlisted Ask me, which picking changes nothing for.
        val unset = selected(null, codex)
        assertEquals("Ask me" to false, unset.label to unset.listed)
        assertEquals(listOf("Auto review", "Read-only", "Full access", "Ask me"), labels(null, codex))
        // An older host lists no modes for such an agent.
        assertEquals(listOf("Ask me"), labels("auto", AgentModels(emptyList(), modes = emptyList())))
        // An unsupported id adds no row.
        val bypass = selected("bypassPermissions", codex)
        assertEquals("Not available" to false, bypass.label to bypass.listed)
        assertEquals(listOf("Auto review", "Read-only", "Full access"), labels("bypassPermissions", codex))
        // Codync's own the list lacks: by its name, to translate.
        val own = selected("approveAll", codex)
        assertEquals(Triple("Approve automatically", false, true), Triple(own.label, own.listed, own.codync))
    }

    @Test fun whileTheListLoadsOnlyTheCurrentOneShows() {
        assertEquals(listOf("Auto"), labels("auto", null))
        assertEquals(listOf("Ask me"), labels(null, null))
        assertEquals(listOf("plan"), labels("plan", null))
        assertTrue(selected("auto", null).codync)
        assertFalse(selected("plan", null).codync)
    }

    @Test fun iconsFollowTheMode() {
        val claude = AgentModels(emptyList(), modes = listOf(AgentMode("default", "Manual"), AgentMode("acceptEdits", "Accept edits"),
            AgentMode("plan", "Plan"), AgentMode("bypassPermissions", "Bypass permissions"), AgentMode("auto", "Auto")))
        assertEquals(listOf("shield", "pencil", "list.bullet.clipboard", "exclamationmark.shield", "shield"),
            ModeChoice.choices("auto", claude).first.map { it.icon })
        assertEquals(listOf("hand.raised", "checkmark.shield"), ModeChoice.choices(null, plain).first.map { it.icon })
        assertEquals("eye", selected("read-only", codex).icon)
        // Antigravity's Turbo (its launch flag, offered under the id of a mode that never asks) warns the same way.
        val agy = AgentModels(emptyList(), modes = listOf(AgentMode("auto", "Auto"), AgentMode("bypassPermissions", "Turbo")))
        assertEquals("exclamationmark.shield", ModeChoice.choices("bypassPermissions", agy).second.icon)
    }

    @Test fun aBotsPermissionMenuIsTheLiveListWithItsTurboAdded() {
        val scoped = AgentModels(emptyList(), modes = listOf(AgentMode("auto", "Auto"), AgentMode("bypassPermissions", "Turbo")))
        val refreshed = AgentModels(emptyList(), modes = listOf(AgentMode("auto", "Auto"), AgentMode("plan", "Plan")))
        assertEquals(listOf("auto", "plan", "bypassPermissions"), refreshed.withTurbo(scoped).modes?.map { it.id })
        assertEquals("no Turbo offered: the list as it is", refreshed, refreshed.withTurbo(null))
        val claude = AgentModels(emptyList(), modes = listOf(AgentMode("bypassPermissions", "Bypass permissions")))
        assertEquals("an agent's own mode by that id stays", claude, claude.withTurbo(scoped))
    }

    @Test fun aModeTheListLacksGoesByTheAgentsNameOfItWhileAnotherWaits() {
        val list = AgentModels(emptyList(), modes = listOf(AgentMode("workspace", "Default"), AgentMode("auto", "Auto review")))
        val (all, custom) = ModeChoice.choices("custom", list, "Custom")
        assertEquals(Triple("Custom", false, 2), Triple(custom.label, custom.codync, all.size))
        assertEquals("the list's own word", "Auto review", ModeChoice.choices("auto", list, "x").second.label)
        assertEquals("Custom", ModeChoice.choices("custom", null, "Custom").second.label)
        assertEquals("Codync's own keeps its name", "Ask me", ModeChoice.choices(null, null, "x").second.label)
    }

    @Test fun anotherAgentKeepsThePickedMode() {
        // One that lacks it runs its stand-in, never Auto for it.
        assertEquals("plan", BotDraft(name = "Bot", mode = "plan").withAgent(Login("codex")).mode)
        assertEquals(null, BotDraft(name = "Bot", mode = null).withAgent(Login("codex")).mode)
    }
}
