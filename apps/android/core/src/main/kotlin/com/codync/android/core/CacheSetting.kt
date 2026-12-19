package com.codync.android.core

/** The switches beside summarizing, in its menu, that decide whether a chat's cache is used well: each with its menu row. */
enum class CacheSetting(val title: String, val explanation: String) {
    /** `idleCompaction`: Codync summarizes a long idle chat before its cache expires. */
    IdleCompaction("Compact while idle", "Recommended. Summarizes a long chat before its cache expires, so the next message costs less."),
    /** `cacheWarming`: the agent's own keep-warm pings. */
    Warming("Keep the cache warm", "Recommended off. The agent sends its own requests to keep the cache from expiring, which uses your plan."),
}

/** A [CacheSetting] as its menu row shows it: checked when [on]; read only where the user's own agent settings decide it ([fromAgent]). */
data class CacheSwitch(val setting: CacheSetting, val on: Boolean, val fromAgent: Boolean) {
    /** The row's line under its title: what it does, or where its value comes from. */
    val detail: String get() = if (fromAgent) FROM_AGENT_DETAIL else setting.explanation

    companion object {
        /** A `…From` value: the user's own agent settings decide it. */
        const val FROM_AGENT = "agent"
        const val FROM_AGENT_DETAIL = "From your agent's settings"

        /** The row for [setting]: the bot's [sent] value where its agent decides ([from], unchecked when unknown), else the
         *  draft's [mine]; none where the bot has neither. */
        fun of(setting: CacheSetting, mine: Boolean?, sent: Boolean?, from: String?): CacheSwitch? = when {
            from == FROM_AGENT -> CacheSwitch(setting, sent == true, fromAgent = true)
            mine != null -> CacheSwitch(setting, mine, fromAgent = false)
            else -> null
        }
    }
}
