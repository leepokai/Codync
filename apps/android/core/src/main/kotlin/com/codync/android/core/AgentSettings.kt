package com.codync.android.core

import kotlinx.serialization.Serializable

/** A model setting (effort, fast…) and the values the agent accepts. */
@Serializable data class ModelOption(val id: String, val name: String, val values: List<ModelOptionValue> = emptyList(), val default: String? = null, val kind: String? = null) {
    val isReasoning: Boolean get() = kind == "reasoning" || id in listOf("effort", "reasoning_effort", "reasoning-effort", "thought_level")
    /** The level [selection] names, when this option lists it: a saved value it no longer lists counts as no override. */
    fun level(selection: String?): Int? = values.indexOfFirst { it.id == selection }.takeIf { it >= 0 }
    /** The agent's own level, when it names one of these. */
    val defaultLevel: Int? get() = level(default)
    /** The level a slider shows: the chosen one, else the agent's own, else the middle one. */
    fun restingLevel(selection: String?): Int = level(selection) ?: defaultLevel ?: ((values.size - 1).coerceAtLeast(0) / 2)
    /** What picking the listed level at [index] saves: no override on the agent's own level (so it keeps following the
     *  agent), else that level. */
    fun selection(index: Int): String? = values[index].id.takeIf { index != defaultLevel }
}
@Serializable data class ModelOptionValue(val id: String, val name: String)
/** The provider an agent with several lists a model under: [name] heads its rows, [model] is what the row says there, and
 *  [label] names the model where no heading does (the closed picker). */
@Serializable data class ModelGroup(val name: String, val model: String, val label: String)
/** [group]: its provider, from an agent with several (null with one, and from older hosts). */
@Serializable data class AgentModel(val id: String, val name: String, val description: String? = null, val options: List<ModelOption>? = null, val optionsError: String? = null,
    val group: ModelGroup? = null) {
    /** What it's called away from its list. */
    val label: String get() = group?.label ?: name
}
/** `fastMode`: the agent offers Fast mode (absent on older hosts). `modes`: its modes, Auto first and listed as `auto`
 *  (absent on older hosts). */
@Serializable data class AgentModels(val models: List<AgentModel>, val currentModelId: String? = null, val fastMode: Boolean? = null, val defaultModelOptions: Boolean? = null,
    val modes: List<AgentMode>? = null) {
    val agentDefault: AgentModel? get() = models.firstOrNull { it.name.lowercase().startsWith("default") }
    /**
     * This list with [scoped]'s Turbo (Antigravity's launch flag, offered per bot under the id of a mode that never asks)
     * where it lacks it: what a bot's permission menu lists, the agent's own modes as current as this list (iOS
     * `addingTurbo`).
     */
    fun withTurbo(scoped: AgentModels?): AgentModels {
        val turbo = scoped?.modes?.firstOrNull { it.id == "bypassPermissions" } ?: return this
        if (modes?.any { it.id == turbo.id } == true) return this
        return copy(modes = (modes ?: emptyList()) + turbo)
    }
    /** What a model picker lists: Default first, the agent's other models, then [selected] when the agent doesn't list it
     *  (before the first provider's heading, when there are some). Only our word for Default is translated. */
    fun options(selected: String?, translate: (String) -> String): List<ModelChoice> {
        val default = agentDefault
        val available = models.filter { it.id != default?.id }
        val current = available.firstOrNull { it.id == currentModelId }
        val choices = mutableListOf(ModelChoice(null, default?.name ?: current?.let { fill(translate("Default · {name}"), "name" to it.label) } ?: translate("Default"), default?.description))
        choices += available.map { ModelChoice(it.id, it.group?.model ?: it.name, it.description, it.group?.name, it.label) }
        if (!selected.isNullOrBlank() && selected != default?.id && available.none { it.id == selected })
            choices.add(if (available.any { it.group != null }) 1 else choices.size, ModelChoice(selected, selected))
        return choices
    }
    /** What a chip calls the model [id]: its name (a provider's model by its label), as the desktop's chip; an unlisted one by its id. */
    fun chipName(id: String): String = models.firstOrNull { it.id == id }?.label ?: id
    fun normalize(selected: String?): String? = selected?.takeIf { it.isNotBlank() && it != agentDefault?.id }
}
/** A row of a model picker: [name] as its row says it, under the heading of its [provider] (null: none), and [label] as the
 *  closed picker says it. */
data class ModelChoice(val id: String?, val name: String, val description: String? = null, val provider: String? = null, val label: String = name) {
    /** Whether a search for [query] finds it: by its name, or its provider's. */
    fun matches(query: String): Boolean = listOfNotNull(name, label, provider).any { it.contains(query, ignoreCase = true) }
}

/** The provider headings over these rows, each by the id of the row it stands above. */
fun List<ModelChoice>.headings(): Map<String?, String> = filterIndexed { i, row -> row.provider != getOrNull(i - 1)?.provider }
    .mapNotNull { row -> row.provider?.let { row.id to it } }.toMap()

/** [model] as a picker's list has it (iOS `AgentModels.listValue`): "" for Default (unset, or the agent's own default). */
fun AgentModels?.listValue(model: String?): String = if (model == this?.agentDefault?.id) "" else model.orEmpty()

/** The listed model [model] runs on: the agent's default (or current) one when unset. */
fun AgentModels?.selected(model: String?): AgentModel? =
    this?.let { catalog -> catalog.models.firstOrNull { it.id == (model ?: catalog.agentDefault?.id ?: catalog.currentModelId) } }

/** The settings shown for [model]: none on Default unless the agent gives its default model settings. */
fun AgentModels?.settings(model: String?): List<ModelOption> =
    if (listValue(model).isNotEmpty() || this?.defaultModelOptions == true) selected(model)?.options.orEmpty() else emptyList()

/** The effort level [model] runs at with [options], by its name, as the panel's slider rests (iOS `effortName`): null where
 *  its settings have no effort. */
fun AgentModels?.effortName(model: String?, options: Map<String, String>): String? =
    settings(model).firstOrNull { it.isReasoning }?.let { it.values.getOrNull(it.restingLevel(options[it.id]))?.name }

/** What a model chip says for [model] (the desktop's chip), in [tr]'s language: the model's name ("Default" for the agent's
 *  own), then the effort level it runs at; null for the agent's own with no effort shown. Before the list comes, the model's id. */
fun AgentModels?.chipText(model: ThreadSetup.Model, tr: (String) -> String): String? {
    val name = model.id?.let { this?.chipName(it) ?: it }
    val effort = effortName(model.id, model.options) ?: return name
    return listOf(name ?: tr("Default"), tr(effort)).joinToString(" · ")
}

/** Whether Standard / Fast shows for [backend]: the agent offers it, it is [on], or [bot]'s sessions on that agent do. */
fun AgentModels?.showsFast(backend: String, on: Boolean, bot: Bot?): Boolean =
    (backend != "custom" && this?.fastMode == true) || on || (bot?.backend == backend && bot.fastModeShown)

@Serializable data class RecentWorkspace(val path: String, val usedAt: Long)
@Serializable data class DirListing(val path: String, val parent: String? = null, val isGit: Boolean = false, val dirs: List<DirItem>,
    val recent: List<RecentWorkspace>? = null, val ancestors: List<DirItem>? = null)
@Serializable data class DirItem(val name: String, val path: String, val isGit: Boolean = false)
