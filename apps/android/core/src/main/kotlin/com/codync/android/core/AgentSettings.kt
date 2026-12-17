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
@Serializable data class AgentModel(val id: String, val name: String, val description: String? = null, val options: List<ModelOption>? = null, val optionsError: String? = null)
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
    fun options(selected: String?): List<ModelChoice> {
        val default = agentDefault
        val available = models.filter { it.id != default?.id }
        val current = available.firstOrNull { it.id == currentModelId }
        val choices = mutableListOf(ModelChoice(null, default?.name ?: current?.let { "Default · ${it.name}" } ?: "Default", default?.description))
        choices += available.map { ModelChoice(it.id, it.name, it.description) }
        if (!selected.isNullOrBlank() && selected != default?.id && available.none { it.id == selected }) choices += ModelChoice(selected, selected)
        return choices
    }
    fun normalize(selected: String?): String? = selected?.takeIf { it.isNotBlank() && it != agentDefault?.id }
}
data class ModelChoice(val id: String?, val name: String, val description: String? = null)

/** [model] as a picker's list has it (iOS `AgentModels.listValue`): "" for Default (unset, or the agent's own default). */
fun AgentModels?.listValue(model: String?): String = if (model == this?.agentDefault?.id) "" else model.orEmpty()

/** The listed model [model] runs on: the agent's default (or current) one when unset. */
fun AgentModels?.selected(model: String?): AgentModel? =
    this?.let { catalog -> catalog.models.firstOrNull { it.id == (model ?: catalog.agentDefault?.id ?: catalog.currentModelId) } }

/** The settings shown for [model]: none on Default unless the agent gives its default model settings. */
fun AgentModels?.settings(model: String?): List<ModelOption> =
    if (listValue(model).isNotEmpty() || this?.defaultModelOptions == true) selected(model)?.options.orEmpty() else emptyList()

/** What a compact model control names for [model] and [options]: the catalog's display name and the reasoning level in use. */
fun AgentModels?.runLabel(model: String?, options: Map<String, String>, defaultName: String,
    defaultModelName: String = "Default · {name}"): String {
    val value = listValue(model)
    val choices = this?.options(model) ?: listOf(ModelChoice(null, defaultName))
    val current = this?.let { catalog -> catalog.models.firstOrNull { it.id == catalog.currentModelId }?.name }
    val modelName = if (value.isEmpty()) this?.agentDefault?.name ?: current?.let { defaultModelName.replace("{name}", it) } ?: defaultName
        else choices.firstOrNull { it.id == value }?.name ?: value
    val effort = settings(model).firstOrNull { it.isReasoning } ?: return modelName
    val level = effort.values.getOrNull(effort.restingLevel(options[effort.id]))?.name ?: return modelName
    return "$modelName · $level"
}

/** Whether Standard / Fast shows for [backend]: the agent offers it, it is [on], or [bot]'s sessions on that agent do. */
fun AgentModels?.showsFast(backend: String, on: Boolean, bot: Bot?): Boolean =
    (backend != "custom" && this?.fastMode == true) || on || (bot?.backend == backend && bot.fastModeShown)

@Serializable data class RecentWorkspace(val path: String, val usedAt: Long)
@Serializable data class DirListing(val path: String, val parent: String? = null, val isGit: Boolean = false, val dirs: List<DirItem>,
    val recent: List<RecentWorkspace>? = null, val ancestors: List<DirItem>? = null)
@Serializable data class DirItem(val name: String, val path: String, val isGit: Boolean = false)
