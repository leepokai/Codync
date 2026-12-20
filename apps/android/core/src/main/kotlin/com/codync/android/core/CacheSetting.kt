package com.codync.android.core

/** The switches beside summarizing, in its menu, that decide whether a chat's cache is used well: each with its menu row. */
enum class CacheSetting(val title: String) {
    /** `idleCompaction`: Codync summarizes a long idle chat before its cache expires, through the agent's own command. */
    IdleCompaction("Compact while idle"),
    /** `cacheWarming`: the agent's own keep-warm pings. */
    Warming("Keep the cache warm"),
}

/** A [CacheSetting] as its menu row shows it: checked when [on]; read only where the user's own agent settings decide it
 *  ([fromAgent]). [via]: what Compact while idle runs, the agent's own compact command (`/compact`), or null where it has
 *  none and Codync starts a new session with a summary. */
data class CacheSwitch(val setting: CacheSetting, val on: Boolean, val fromAgent: Boolean, val via: String? = null) {
    /** The row's line under its title, in English (the menu translates it): where its value comes from, what Compact
     *  while idle runs named after [agent] (the bot's agent, "Claude Code") or Off, or what keeping the cache warm does. */
    fun detail(agent: String): String = when {
        fromAgent -> FROM_AGENT_DETAIL
        setting == CacheSetting.Warming -> WARMING_DETAIL
        !on -> "Off"
        via == null -> "On · a new session with a summary"
        else -> fill("On · Codync runs {agent}'s own {command}", "agent" to agent, "command" to via)
    }

    companion object {
        /** A `…From` value: the user's own agent settings decide it. */
        const val FROM_AGENT = "agent"
        const val FROM_AGENT_DETAIL = "From your agent's settings"
        const val WARMING_DETAIL = "Recommended off. The agent sends its own requests to keep the cache from expiring, which uses your plan."

        /** The row for [setting]: the bot's [sent] value where its agent decides ([from], unchecked when unknown), else the
         *  draft's [mine]; none where the bot has neither. [via]: what it runs, for Compact while idle. */
        fun of(setting: CacheSetting, mine: Boolean?, sent: Boolean?, from: String?, via: String? = null): CacheSwitch? = when {
            from == FROM_AGENT -> CacheSwitch(setting, sent == true, fromAgent = true, via = via)
            mine != null -> CacheSwitch(setting, mine, fromAgent = false, via = via)
            else -> null
        }
    }
}
