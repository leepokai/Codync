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

/** How Doubao's picture sits on its bot (iOS `AgentPortraits`). Icon keeps the chosen icon large. */
internal enum class AgentPortrait(val value: String) {
    Original("original"), Icon("icon");

    companion object {
        fun stored(value: String?) = entries.firstOrNull { it.value == value } ?: Icon
    }
}

/** Original shows only the agent's picture, for every bot. */
internal fun showsOriginalPortrait(style: AgentPortrait) = style == AgentPortrait.Original

/** Device-wide UI preference, independent of the active account and host. */
internal object AppearancePreferences {
    private var stored: SharedPreferences? = null
    private val current = MutableStateFlow(Appearance.System)
    val mode = current.asStateFlow()
    private val logos = MutableStateFlow(true)
    /** The roster marks each bot with its agent's logo while the bots run more than one agent (iOS `AgentLogos`). */
    val agentLogos = logos.asStateFlow()
    private val portraits = MutableStateFlow(AgentPortrait.Icon)
    /** Doubao as only its picture, or the chosen icon large with Doubao in the corner. */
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
