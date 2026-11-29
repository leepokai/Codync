package com.codync.android.core

import org.junit.Assert.*
import kotlinx.serialization.json.*
import org.junit.Test

class AgentSettingsTest {
    @Test fun `effort rests on the chosen level else the agent's own else the middle`() {
        val levels = { ids: List<String> -> ids.map { ModelOptionValue(it, it.uppercase()) } }
        val effort = ModelOption("effort", "Effort", levels(listOf("low", "medium", "high")), default = "medium")
        assertEquals(2, effort.level("high"))
        assertEquals(2, effort.restingLevel("high"))
        assertEquals(1, effort.defaultLevel)
        assertEquals(1, effort.restingLevel(null))
        // A saved level the model no longer lists counts as no override.
        assertNull(effort.level("xhigh"))
        assertEquals(1, effort.restingLevel("xhigh"))
        // A default the agent doesn't list: the knob rests on the middle level.
        val unlisted = ModelOption("effort", "Effort", levels(listOf("a", "b", "c", "d", "e")), default = "max")
        assertNull(unlisted.defaultLevel)
        assertEquals(2, unlisted.restingLevel(null))
        assertEquals(0, ModelOption("effort", "Effort", levels(listOf("only"))).restingLevel(null))
    }

    @Test fun `picking the agent's own effort removes the override`() {
        val levels = { ids: List<String> -> ids.map { ModelOptionValue(it, it.uppercase()) } }
        val effort = ModelOption("effort", "Effort", levels(listOf("low", "medium", "high")), default = "medium")
        assertEquals("low", effort.selection(0))
        assertNull(effort.selection(1))
        assertEquals("high", effort.selection(2))
        assertNull(effort.selection(3))
        // Without a listed level of its own, every level is saved, the middle one too.
        assertEquals("b", ModelOption("effort", "Effort", levels(listOf("a", "b", "c")), default = "max").selection(1))
    }

    @Test fun `agent default folds into one choice while an unknown saved model survives`() {
        val catalog = WireJson.decodeFromString<AgentModels>("""{"models":[{"id":"default-id","name":"Default (recommended)","description":"Agent choice"},{"id":"on-host","name":"Host model"}],"currentModelId":"on-host","future":true}""")
        val choices = catalog.options("removed-model")
        assertEquals(listOf(null, "on-host", "removed-model"), choices.map { it.id })
        assertEquals("Default (recommended)", choices.first().name)
        assertNull(catalog.normalize("default-id"))
        assertEquals("removed-model", catalog.normalize("removed-model"))
        assertEquals("Default · Host model", catalog.copy(models = catalog.models.drop(1)).options(null).first().name)
        assertEquals(listOf(ModelChoice(null, "Default")), AgentModels(emptyList()).options(null))
        // The agent's own default reads as Default, and Default shows no settings unless the agent gives it some.
        assertEquals("", catalog.listValue("default-id"))
        assertEquals("on-host", catalog.listValue("on-host"))
        assertEquals("on-host", catalog.copy(models = catalog.models.drop(1)).selected(null)?.id)
        assertEquals(emptyList<ModelOption>(), catalog.settings(null))
        assertFalse((null as AgentModels?).showsFast("custom", on = false, bot = null))
        assertTrue(catalog.copy(fastMode = true).showsFast("codex", on = false, bot = null))
    }

    @Test fun `new bot defaults preserve host connectors and a nullable notification toggle turns off`() {
        val draft = BotDraft(command = "stale custom command")
        assertFalse("an unnamed bot is only created, never saved", draft.isValid)
        assertTrue(draft.copy(name = "Scout").isValid)
        // Left unset, the host turns on every connector and skill.
        assertEquals(JsonNull, draft.body()["connectors"])
        assertEquals(JsonNull, draft.body()["skills"])
        assertEquals(JsonNull, draft.body()["command"])
        // An unset switch is left out: the host's booleans don't take null.
        assertFalse("fastMode" in draft.body() || "notify" in draft.body())
        assertFalse(draft.toggleNotifications().notify!!)
        assertTrue(draft.toggleNotifications().toggleNotifications().notify!!)
        assertFalse(draft.copy(id = "existing", name = "  ").isValid)
        assertEquals("private-agent", draft.copy(backend = "custom", command = "private-agent").body()["command"]?.jsonPrimitive?.content)
    }
}
