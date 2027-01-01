package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.GroupTask
import com.codync.android.core.GroupTaskStatus
import com.codync.android.core.SourceKind
import com.codync.android.core.GroupChat
import com.codync.android.core.ThreadAwaiting
import com.codync.android.core.ThreadPhase
import com.codync.android.core.WorkTask
import com.codync.android.core.WorkStatus
import com.codync.android.core.WaitKind
import com.codync.android.core.fill

// What the capsule, the roster and the timeline's rows say about a bot's work, in the app's language ([tr]). A title
// and a result are the bot's own words and stay as written; an activity is the host's interface phrase.

private fun counted(text: String, count: Int, tr: (String) -> String) = fill(tr(text), "count" to "$count")

/** `2 working · 3 waiting`, a part left out at none; empty with neither. */
internal fun workCounts(work: List<WorkTask>, tr: (String) -> String): String {
    val working = work.count { it.status == WorkStatus.Working }
    val waiting = work.count { it.status == WorkStatus.Waiting }
    return listOfNotNull(counted("{count} working", working, tr).takeIf { working > 0 }, counted("{count} waiting", waiting, tr).takeIf { waiting > 0 })
        .joinToString(" · ")
}

/** What the capsule says after `Work ·`. */
internal data class CapsuleLabel(
    /** Its mark, as a task's: one needs the user, else one works, else they all wait. */
    val mark: WorkStatus,
    val text: String,
    /** Since when the one working task does what [text] says ([WorkTask.activeSince], not the task's whole time): the
     *  capsule's time. Null when nothing of it runs right now, and when it counts tasks instead. */
    val since: Long?,
    /** The one task a thread has, which the capsule's Stop stops; null with none or several. */
    val stops: WorkTask?,
)

/** The capsule while any task is live or waiting; null otherwise. */
internal fun capsuleLabel(work: List<WorkTask>, tr: (String) -> String): CapsuleLabel? {
    val live = work.filter { it.status.live }
    val waiting = work.count { it.status == WorkStatus.Waiting }
    if (live.isEmpty() && waiting == 0) return null
    val stops = live.singleOrNull()
    return when {
        live.any { it.status == WorkStatus.NeedsYou } ->
            CapsuleLabel(WorkStatus.NeedsYou, listOf(tr("Needs you"), workCounts(work, tr)).filter(String::isNotEmpty).joinToString(" · "), null, stops)
        stops != null && waiting == 0 ->
            CapsuleLabel(WorkStatus.Working, (phaseWords(stops) ?: stops.activity.ifEmpty { null })?.let(tr) ?: stops.title, stops.activeSince, stops)
        else -> CapsuleLabel(if (live.isEmpty()) WorkStatus.Waiting else WorkStatus.Working, workCounts(work, tr), null, stops)
    }
}

/** What the capsule over a thread's composer says after `Background ·`, and since when (the oldest piece began). */
internal data class BackgroundLabel(val text: String, val since: Long)

/** The capsule while [task]'s thread's agent runs work in the background: what the one piece does, or the names of several; null while nothing runs there.
 *  Work its agent gives no name has the host's words for one. */
internal fun backgroundLabel(task: WorkTask, tr: (String) -> String): BackgroundLabel? {
    val first = task.background.firstOrNull() ?: return null
    val text = if (task.background.size == 1) listOfNotNull(tr(first.name).takeIf(String::isNotEmpty), first.activity).joinToString(" · ")
        else task.background.joinToString(", ") { tr(it.name) }
    return BackgroundLabel(text, first.startedAt)
}

/** How a roster row's line reads: what needs the user, something going on (the moving mark), plain words, or a failure. */
internal enum class BotLineKind { NeedsYou, Working, Waiting, Failed }

internal data class BotLine(val kind: BotLineKind, val text: String)

/**
 * A roster row's line while something goes on, the most pressing thing first (iOS `Bot.rosterLine`): the chat or one
 * of its tasks needs the user, what its chat does, how many tasks work and wait (either part alone when the other is none),
 * or the last words of a turn that failed. Null while nothing does.
 */
internal fun botLine(bot: Bot, tr: (String) -> String): BotLine? {
    val needsYou = bot.status == "needsYou"
    val working = bot.work.count { it.status == WorkStatus.Working }
    val waiting = bot.work.count { it.status == WorkStatus.Waiting }
    return when {
        needsYou -> BotLine(BotLineKind.NeedsYou, tr(bot.activity.ifEmpty { "Needs approval" }))
        bot.work.any { it.status == WorkStatus.NeedsYou } -> BotLine(BotLineKind.NeedsYou, tr(WorkStatus.NeedsYou.title))
        bot.status == "working" -> BotLine(BotLineKind.Working, tr(bot.activity.ifEmpty { "Working…" }))
        working > 0 -> BotLine(BotLineKind.Working, workCounts(bot.work, tr))
        waiting > 0 -> BotLine(BotLineKind.Waiting, workCounts(bot.work, tr))
        bot.status == "failed" -> BotLine(BotLineKind.Failed, messagePreview(bot.lastLine(tr) ?: tr("Something went wrong")))
        else -> null
    }
}

/**
 * A bot's line outside the chat (the ongoing notification), in the roster row's order: `Needs you` when a task waits
 * on the user, else the chat's own activity, else how many tasks work and wait; empty when there is none to say (its
 * status then).
 */
internal fun outsideLine(bot: Bot, tr: (String) -> String): String = when {
    bot.work.any { it.status == WorkStatus.NeedsYou } -> tr("Needs you")
    bot.isWorking && bot.activity.isNotEmpty() -> tr(bot.activity)
    else -> workCounts(bot.work, tr)
}

/** Which outside app started it, under the thread's title; null for the user's own. */
internal fun startedByLine(task: WorkTask, tr: (String) -> String): String? =
    task.startedBy?.label?.takeIf { it.isNotEmpty() }?.let { tr("Started by {name} (MCP)").replace("{name}", it) }

/** The group chat, or the conversation with another bot (one of [bots]), its bot started it from, under the thread's
 *  title; null for any other. */
internal fun groupLine(task: WorkTask, tr: (String) -> String, bots: List<Bot> = emptyList()): String? {
    val from = task.group?.takeIf { it.name.isNotEmpty() } ?: return null
    val conversation = bots.any { it.id == from.id && it.conversation != null }
    return fill(tr(if (conversation) "From conversation {name}" else "From group {name}"), "name" to from.name)
}

/** A member's line about its task in a group, as its bubble shows it: how the task stands (the template translated first,
 *  then the title, which is content), and under it what it reported, or the computer's words for why it didn't finish. */
internal fun groupTaskLines(link: GroupTask, tr: (String) -> String): Pair<String, String?> =
    fill(tr(link.status.template), "title" to link.title) to
        if (link.status == GroupTaskStatus.Done) link.summary else link.summary?.let(tr)

/** Why a waiting task waits; [clock] writes when one waiting for a limit to reset goes on. */
internal fun waitText(task: WorkTask, tr: (String) -> String, clock: (Long) -> String): String {
    if (task.cutIn) return tr("Was cut in on; starts again")
    val wait = task.wait ?: return tr(WorkStatus.Waiting.title)
    return when (wait.kind) {
        WaitKind.Next -> tr("Next up")
        WaitKind.Behind -> counted("{count} ahead", wait.ahead, tr)
        WaitKind.After -> tr("Follows what it works on")
        WaitKind.Usage -> wait.agent?.takeIf { it.isNotEmpty() }?.let { tr("Waiting: {agent} usage near limit").replace("{agent}", it) }
            ?: tr("Waiting: usage near limit")
        WaitKind.LimitReset -> wait.at?.let { fill(tr("Waiting: resends at {time}"), "time" to clock(it)) } ?: tr("Waiting for a usage limit to reset")
    }
}

/**
 * Why a thread that takes no message has no composer: another bot's request has an owner already, and so does a routine's
 * run on an older host (`routineRunsTalk` false; on a current one a run that takes no message has no thread yet).
 * Null for the bot's own task (it takes messages, or has no thread to write to yet): nothing to say.
 */
internal fun readOnlyLine(task: WorkTask, routineRunsTalk: Boolean): String? = when (task.source?.kind) {
    SourceKind.Routine -> if (routineRunsTalk) null else "Read only: a routine's run"
    SourceKind.Request -> "Read only: another bot's request"
    null -> null
}

/**
 * What a working task's thread does between turns, as its host's `phase` says: a phrase to look up. Null during a turn
 * (its activity says more), and from an older host.
 */
internal fun phaseWords(task: WorkTask): String? = when (task.phase) {
    ThreadPhase.Background -> "In the background"
    ThreadPhase.Awaiting -> when (task.awaiting) {
        ThreadAwaiting.User -> "Needs you"
        ThreadAwaiting.Chat -> "Waiting for the chat's answer"
        ThreadAwaiting.Thread -> "Waiting for another thread"
        ThreadAwaiting.Bot -> "Waiting for another bot"
        ThreadAwaiting.Resend -> "Waiting to resend"
        null -> null
    }
    ThreadPhase.Settling -> "Writing its report"
    ThreadPhase.Turn, null -> null
}

/** A task's second line: why it waits ([waitText]), what its thread does, or how it ended (a failed or stopped one says why). */
internal fun taskLine(task: WorkTask, tr: (String) -> String, clock: (Long) -> String): String = when (task.status) {
    WorkStatus.Waiting -> waitText(task, tr, clock)
    WorkStatus.Working -> tr(phaseWords(task) ?: task.activity.ifEmpty { task.status.title })
    WorkStatus.Failed, WorkStatus.Stopped -> tr(task.result.ifEmpty { task.status.title })
    WorkStatus.Done -> tr(if (task.planOpen) "Planning" else task.status.title)
    WorkStatus.NeedsYou -> tr(task.status.title)
}

/** A group chat's line beside its group (desktop `groupChatLine`): it needs the user, else what it does. */
internal fun groupChatLine(reply: GroupChat, tr: (String) -> String): String = when {
    reply.status == WorkStatus.NeedsYou -> tr("Needs you")
    else -> tr(reply.activity.ifEmpty { "Replying in the group" })
}
