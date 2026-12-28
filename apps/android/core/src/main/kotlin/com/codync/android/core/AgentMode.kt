package com.codync.android.core

import kotlinx.serialization.Serializable

/**
 * One of the modes an agent works in (Claude's Manual / Plan / Auto, Codex's Read-only / Auto review…), as `agentModels`
 * lists them: its Auto mode first and listed as [AUTO]. An agent without modes of its own lists Codync's two instead:
 * [ASK] and [APPROVE_ALL].
 */
@Serializable data class AgentMode(val id: String, val name: String, val description: String? = null) {
    companion object {
        /** Codync's id for the agent's Auto mode, whatever the agent calls it: new bots start there. */
        const val AUTO = "auto"
        /** Codync's own modes, for an agent without modes: ask about every request, or approve them all. */
        const val ASK = "ask"
        const val APPROVE_ALL = "approveAll"
    }
}

/**
 * What a running turn still works in while the mode the user picked waits for the next turn ([Bot.modeWaits], a thread's
 * [ThreadPermissions.waits]): [name] is the agent's own of the one it works in, [next] the id of the one that waits
 * (null: the agent's default).
 */
@Serializable data class ModeWaits(val name: String, val next: String? = null)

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
            names("plan") -> "list.bullet.clipboard"
            names("read") -> "eye"
            names("edit") -> "pencil"
            names("bypass", "full", "danger", "yolo", "turbo") -> "exclamationmark.shield"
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
            else -> unlisted(id, id, codync = false)
        }

        /**
         * The permission choices for a bot's [mode] and the one it shows as: the agent's modes as its model list gives
         * them (for an agent without modes, Codync's Ask me and Approve automatically). A bot without a mode, or in Auto on
         * an agent that lacks it, works in the agent's default and asks: Ask me (an unlisted one where the list has none);
         * one in Codync's own the list lacks shows as that one, and an unsupported id as Not available. While the list loads ([catalog] null), only the current one.
         * [name]: what the agent calls a mode its list may lack.
         */
        fun choices(mode: String?, catalog: AgentModels?, name: String? = null): Pair<List<ModeChoice>, ModeChoice> {
            val modes = catalog?.modes
            val named = if (mode == null || name == null) null else unlisted(mode, name, codync = false)
            if (modes == null) {
                val own = when (mode) {
                    null -> askMe
                    AgentMode.AUTO -> unlisted(mode, "Auto", codync = true)
                    else -> unlisted(mode)
                }
                val current = if (own.codync) own else named ?: own
                return listOf(current) to current
            }
            val all = modes.map { ModeChoice(it.id, it.name, it.description, codync = it.id == AgentMode.ASK || it.id == AgentMode.APPROVE_ALL) }
            val asks = mode == null || (mode == AgentMode.AUTO && all.none { it.id == AgentMode.AUTO })
            val found = all.firstOrNull { it.id == mode } ?: all.firstOrNull { asks && it.id == AgentMode.ASK }
            if (found != null) return all to found
            val shown = if (asks) askMe else unlisted(mode)
            if (!shown.codync && named != null) return all to named
            if (!shown.codync && all.any { !it.codync }) return all to unlisted(shown.id, "Not available", codync = true)
            return all + shown to shown
        }
    }
}
