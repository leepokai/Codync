package com.codync.android

import android.content.Context
import android.content.SharedPreferences
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

/** A device preference of the chats (Settings › Chat), kept under [key]: [default] until the user switches it. */
internal abstract class ChatPreference(private val key: String, private val default: Boolean) {
    private var stored: SharedPreferences? = null
    private val current = MutableStateFlow(default)
    val enabled = current.asStateFlow()

    fun initialize(context: Context) {
        val preferences = context.getSharedPreferences("codync-chat", Context.MODE_PRIVATE)
        stored = preferences
        current.value = preferences.getBoolean(key, default)
    }

    fun set(on: Boolean) {
        stored?.edit()?.putBoolean(key, on)?.apply()
        current.value = on
    }
}

/** The working pill unfolds the turn's thinking and steps. Off (the default) keeps the chat to its messages (iOS
 *  `ThinkingDetails`). */
internal object ThinkingDetails : ChatPreference("showThinkingDetails", false)

/** The chats show routines' run lines ([com.codync.android.core.Entry.isRoutineStatus]); on by default (iOS `RoutineRuns`). */
internal object RoutineRuns : ChatPreference("showRoutineRuns", true)
