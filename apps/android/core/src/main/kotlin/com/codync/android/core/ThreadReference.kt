package com.codync.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** Which thread is meant (iOS `ThreadReference`): the bot [botId] of [computerId] holds it, and its [name] there. */
@Serializable data class ThreadReference(val computerId: String, val botId: String, val name: Name) {
    /** By its task, as its computer's lists name it, or by the bot its chat is with, which is all a notification says. */
    @Serializable sealed interface Name {
        @Serializable @SerialName("task") data class Task(val id: String) : Name
        @Serializable @SerialName("thread") data class Thread(val id: String) : Name
    }

    /** Whether [task], of its bot, is the one it names. */
    fun names(task: WorkTask): Boolean = when (name) {
        is Name.Task -> task.id == name.id
        is Name.Thread -> task.thread == name.id
    }
}
