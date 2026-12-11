package com.codync.android.core

import kotlinx.serialization.Serializable

/**
 * One of the modes an agent works in (Claude's Manual / Plan / Auto, Codex's Read-only / Auto review…), as `agentModels`
 * lists them: its Auto mode first and listed as [AUTO]. An agent without modes of its own lists Codync's Ask me / Approve
 * automatically, plus Turbo for an eligible Antigravity bot.
 */
@Serializable data class AgentMode(val id: String, val name: String, val description: String? = null) {
    companion object {
        /** Codync's id for the agent's Auto mode, whatever the agent calls it: new bots start there. */
        const val AUTO = "auto"
        /** Codync's own modes, for an agent without modes: ask about every request, or approve them all. */
        const val ASK = "ask"
        const val APPROVE_ALL = "approveAll"
        /** Antigravity's Turbo: official `agy acp` runs with permissions skipped. */
        const val TURBO = "turbo"
    }
}

/**
 * A mode the permission control offers (iOS and the desktop's `ModeChoice`). [label] and [note] are the agent's words,
 * untranslated, unless [codync] (Codync's own Ask me / Approve automatically / Auto, to translate). An unlisted one only
 * shows what the bot runs in: picking it changes nothing.
 */
data class ModeChoice(val id: String, val label: String, val note: String? = null, val codync: Boolean = false, val listed: Boolean = true) {
    /** The mode as an SF Symbol name: asking, approving everything, or the agent's own mode read from its name. */
    val icon: String get() {
        fun names(vararg words: String) = words.any { label.contains(it, ignoreCase = true) }
        return when {
            id == AgentMode.ASK -> "hand.raised"
            id == AgentMode.APPROVE_ALL -> "checkmark.shield"
            id == AgentMode.TURBO -> "bolt"
            names("plan") -> "list.bullet.clipboard"
            names("read") -> "eye"
            names("edit") -> "pencil"
            names("bypass", "full", "danger", "yolo") -> "exclamationmark.shield"
            else -> "shield"
        }
    }

    companion object {
        private fun unlisted(id: String, label: String, codync: Boolean) = ModeChoice(id, label, codync = codync, listed = false)
        private val askMe = unlisted(AgentMode.ASK, "Ask me", codync = true)

        /** A mode the list lacks: Codync's own by its name, any other by its id. */
        private fun unlisted(id: String) = when (id) {
            AgentMode.ASK -> askMe
            AgentMode.APPROVE_ALL -> unlisted(id, "Approve automatically", codync = true)
            AgentMode.TURBO -> unlisted(id, "Turbo", codync = true)
            else -> unlisted(id, id, codync = false)
        }

        /**
         * The permission choices for a bot's [mode] and the one it shows as: the agent's modes as its model list gives
         * them (for an agent without modes, Codync's Ask me and Approve automatically). A bot without a mode, or in Auto on
         * an agent that lacks it, works in the agent's default and asks: Ask me (an unlisted one where the list has none);
         * one in Codync's own the list lacks shows as that one, and one in any other as that mode's id, never as more
         * careful than it is. While the list loads ([catalog] null), only the current one.
         */
        fun choices(mode: String?, catalog: AgentModels?): Pair<List<ModeChoice>, ModeChoice> {
            val modes = catalog?.modes
            if (modes == null) {
                val current = when (mode) {
                    null -> askMe
                    AgentMode.AUTO -> unlisted(mode, "Auto", codync = true)
                    else -> unlisted(mode)
                }
                return listOf(current) to current
            }
            val all = modes.map { ModeChoice(it.id, it.name, it.description, codync = it.id == AgentMode.ASK || it.id == AgentMode.APPROVE_ALL || it.id == AgentMode.TURBO) }
            val asks = mode == null || (mode == AgentMode.AUTO && all.none { it.id == AgentMode.AUTO })
            val found = all.firstOrNull { it.id == mode } ?: all.firstOrNull { asks && it.id == AgentMode.ASK }
            if (found != null) return all to found
            val shown = if (asks || mode == null) askMe else unlisted(mode)
            return all + shown to shown
        }
    }
}
