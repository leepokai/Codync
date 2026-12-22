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
        // Without a listed level of its own, every level is saved, the middle one too.
        assertEquals("b", ModelOption("effort", "Effort", levels(listOf("a", "b", "c")), default = "max").selection(1))
    }

    @Test fun `models of several providers list under their headings`() {
        val catalog = WireJson.decodeFromString<AgentModels>("""{"models":[{"id":"auto","name":"Auto"},
            {"id":"or/gpt","name":"GPT-5.4","group":{"name":"OpenRouter","model":"GPT-5.4","label":"GPT-5.4 · OpenRouter"}},
            {"id":"or/glm","name":"GLM-5","group":{"name":"OpenRouter","model":"GLM-5","label":"GLM-5"}},
            {"id":"gpt","name":"GPT-5.4","group":{"name":"OpenAI","model":"GPT-5.4","label":"GPT-5.4 · OpenAI"}}],"currentModelId":"or/glm"}""")
        val choices = catalog.options("gone")
        assertEquals("a saved model the list lacks comes before the first provider", listOf(null, "gone", "auto", "or/gpt", "or/glm", "gpt"), choices.map { it.id })
        assertEquals(listOf("Default · GLM-5", "gone", "Auto", "GPT-5.4", "GLM-5", "GPT-5.4"), choices.map { it.name })
        assertEquals("GPT-5.4 · OpenAI", choices.last().label)
        assertEquals("the closed chip names the model as the desktop's does; an unlisted one by its id", listOf("GPT-5.4 · OpenAI", "GLM-5", "Auto", "gone"),
            listOf("gpt", "or/glm", "auto", "gone").map(catalog::chipName))
        assertEquals(mapOf<String?, String>("or/gpt" to "OpenRouter", "gpt" to "OpenAI"), choices.headings())
        assertEquals(listOf("or/gpt", "or/glm"), choices.filter { it.matches("openrouter") }.map { it.id })
    }

    @Test fun `the model chip names the model and the effort it runs at, as the desktop's chip`() {
        val catalog = WireJson.decodeFromString<AgentModels>("""{"models":[
            {"id":"deep","name":"Deep Model","options":[{"id":"effort","name":"Effort","default":"medium",
              "values":[{"id":"low","name":"Low"},{"id":"medium","name":"Medium"},{"id":"high","name":"High"}]}]},
            {"id":"plain","name":"Plain Model"}]}""")
        assertEquals("the saved level", "Deep Model · High", catalog.chipText(ThreadSetup.Model("deep", mapOf("effort" to "high")), "Default"))
        assertEquals("no override: the agent's own level", "Deep Model · Medium", catalog.chipText(ThreadSetup.Model("deep"), "Default"))
        assertEquals("a level the model no longer lists", "Deep Model · Medium", catalog.chipText(ThreadSetup.Model("deep", mapOf("effort" to "xhigh")), "Default"))
        assertEquals("a model without effort", "Plain Model", catalog.chipText(ThreadSetup.Model("plain"), "Default"))
        assertNull("the agent's default with no settings shown", catalog.chipText(ThreadSetup.Model(), "Default"))
        assertEquals("before the list comes, the id", "deep", (null as AgentModels?).chipText(ThreadSetup.Model("deep", mapOf("effort" to "high")), "Default"))
        val withDefaults = catalog.copy(models = listOf(catalog.models[0].copy(id = "def", name = "Default (recommended)")) + catalog.models,
            defaultModelOptions = true)
        assertEquals("the agent's default shows its effort when the agent gives it settings", "Default · Low",
            withDefaults.chipText(ThreadSetup.Model(null, mapOf("effort" to "low")), "Default"))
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
        assertEquals(JsonNull, draft.body(null)["connectors"])
        assertEquals(JsonNull, draft.body(null)["skills"])
        assertEquals(JsonNull, draft.body(null)["command"])
        // An unset switch is left out: the host's booleans don't take null.
        assertFalse("fastMode" in draft.body(null) || "notify" in draft.body(null))
        assertFalse(draft.toggleNotifications().notify!!)
        assertTrue(draft.toggleNotifications().toggleNotifications().notify!!)
        assertFalse(draft.copy(id = "existing", name = "  ").isValid)
        assertEquals("private-agent", draft.copy(backend = "custom", command = "private-agent").body(null)["command"]?.jsonPrimitive?.content)
    }

    // #786: a save that keeps the bot's built-in agent keeps its own command; another agent drops it.
    @Test fun `a save on the bot's own built-in agent keeps its own command`() {
        val hermes = Bot(id = "b1", backend = "hermes", command = "/opt/hermes -p work acp")
        val draft = BotDraft.from(hermes)
        assertEquals(hermes.command, draft.body(hermes)["command"]?.jsonPrimitive?.content)
        assertEquals(JsonNull, draft.copy(backend = "claude").body(hermes)["command"])
        assertEquals(hermes.command, draft.copy(backend = "custom").body(hermes)["command"]?.jsonPrimitive?.content)
    }

    @Test fun `a command typed under Custom is dropped when the bot's own agent is picked again`() {
        val hermes = Bot(id = "b1", backend = "hermes", command = "/opt/hermes -p work acp")
        val draft = BotDraft.from(hermes).copy(command = "my-agent --acp")
        assertEquals(hermes.command, draft.body(hermes)["command"]?.jsonPrimitive?.content)
        assertEquals(JsonNull, draft.body(hermes.copy(command = null))["command"])
    }
}
