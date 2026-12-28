package com.codync.android.core

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** What a group's line about a member's task says of it (`data.groupTask.status`), with its line's template, a phrase to look up. */
enum class GroupTaskStatus(val wire: String, val template: String) {
    Started("started", "Started: {title}"), Done("done", "Finished: {title}"),
    Failed("failed", "Couldn't finish: {title}"), Stopped("stopped", "Stopped: {title}");

    companion object {
        /** Null for one this app doesn't know (a newer host's). */
        fun of(wire: String?): GroupTaskStatus? = entries.firstOrNull { it.wire == wire }
    }
}

/**
 * A member's line in a group chat about a task it started there (`add_task` in its chat there; iOS `GroupTask`): the host's
 * `data.groupTask` on that member's message. The message's text is the English line an older app shows; this app words it
 * from [status] and opens the member's ([bot]) thread of [task].
 */
data class GroupTask(val bot: String, val task: String, val title: String, val status: GroupTaskStatus, val summary: String? = null)

/** A member's line about its task in a group; null for any other message, and for one that doesn't read (it shows as its text). */
val Entry.groupTask: GroupTask? get() {
    val marker = data["groupTask"] as? JsonObject ?: return null
    fun text(key: String) = (marker[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
    val bot = text("bot")?.takeIf { it.isNotEmpty() } ?: return null
    val task = text("task")?.takeIf { it.isNotEmpty() } ?: return null
    val status = GroupTaskStatus.of(text("status")) ?: return null
    return GroupTask(bot, task, text("title").orEmpty(), status, text("summary")?.takeIf { it.isNotEmpty() })
}

/** What a tap on a [GroupTask] line opens (iOS `GroupTask.Target`). */
enum class GroupTaskTarget { Thread, Chat }

/**
 * What a tap on this line opens, from the member's work ([memberWork], null without the member): its thread on the task
 * while the task is in its box, else its chat; nothing once the member is gone.
 */
fun GroupTask.target(memberWork: List<WorkTask>?): GroupTaskTarget? = when {
    memberWork == null -> null
    memberWork.any { it.id == task } -> GroupTaskTarget.Thread
    else -> GroupTaskTarget.Chat
}
