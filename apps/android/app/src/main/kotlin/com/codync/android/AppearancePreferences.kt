package com.codync.android

import android.content.Context
import android.content.SharedPreferences
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

internal enum class Appearance(val value: String, val label: String) {
    System("system", "System"), Light("light", "Light"), Dark("dark", "Dark");

    fun isDark(system: Boolean): Boolean = when (this) {
        System -> system
        Light -> false
        Dark -> true
    }
}

/** How a bot's agent shows on the roster (iOS `AgentPortrait`): [Original] its picture alone, [Icon] the chosen icon large with the agent's logo in the corner. */
internal enum class AgentPortrait(val value: String) {
    Original("original"), Icon("icon");

    companion object {
        fun stored(value: String?) = entries.firstOrNull { it.value == value } ?: Icon
    }
}

/** Device-wide UI preference, independent of the active account and host. */
internal object AppearancePreferences {
    private var stored: SharedPreferences? = null
    private val current = MutableStateFlow(Appearance.System)
    val mode = current.asStateFlow()
    private val logos = MutableStateFlow(true)
    /** The roster marks each bot with its agent's logo while the bots run more than one agent (iOS `AgentLogos`). */
    val agentLogos = logos.asStateFlow()
    private val portraits = MutableStateFlow(AgentPortrait.Icon)
    /** Each bot's agent picture alone, or the chosen icon large with the agent's logo in the corner. */
    val agentPortrait = portraits.asStateFlow()

    fun initialize(context: Context) {
        val preferences = context.getSharedPreferences("codync-appearance", Context.MODE_PRIVATE)
        stored = preferences
        current.value = Appearance.entries.firstOrNull { it.value == preferences.getString("mode", null) } ?: Appearance.System
        logos.value = preferences.getBoolean("showAgentLogos", true)
        portraits.value = AgentPortrait.stored(preferences.getString("agentPortrait", null))
    }

    fun select(value: Appearance) {
        stored?.edit()?.putString("mode", value.value)?.apply()
        current.value = value
    }

    fun showAgentLogos(on: Boolean) {
        stored?.edit()?.putBoolean("showAgentLogos", on)?.apply()
        logos.value = on
    }

    fun selectPortrait(value: AgentPortrait) {
        stored?.edit()?.putString("agentPortrait", value.value)?.apply()
        portraits.value = value
    }
}
