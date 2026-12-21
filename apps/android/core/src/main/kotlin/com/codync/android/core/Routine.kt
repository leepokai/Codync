package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.*
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

/** Schedules execute on the host. Raw triggers retain fields the mobile editor does not edit. */
@Serializable data class Routine(
    val id: String, val botId: String, val name: String, val instruction: String,
    val triggers: List<JsonObject>, val enabled: Boolean,
    val createdAt: Long = 0, val updatedAt: Long = 0,
    val triggerDescriptions: List<String> = emptyList(), val nextRunAt: Long? = null,
    val timeoutSeconds: Int? = null, val lastError: String? = null,
    /** The folder its runs work in, each in a thread of its own; null: where the bot works. */
    val folder: String? = null,
    /** Its agent needs the user (a sign-in, an install): its scheduled runs wait until that agent works. */
    val needsSetup: RoutineSetupNeed? = null,
) {
    /** A routine waiting for its agent: the line saying so, through `tr`; null when it isn't waiting. */
    fun waitingLine(tr: (String) -> String = { it }): String? {
        val need = needsSetup ?: return null
        val text = if (need.setup == "install") "Waiting for {agent} to be installed" else "Waiting for {agent} sign-in"
        return tr(text).replace("{agent}", need.name)
    }

    val keepsOriginal: Boolean get() = triggers.size != 1 || triggers.single()["type"]?.jsonPrimitive?.content !in listOf("cron", "webhook")
    val hasWebhook: Boolean get() = triggers.any { it["type"]?.jsonPrimitive?.content in listOf("webhook", "event") }

    /** When it runs: each schedule line through `tr`, joined. */
    fun scheduleLine(tr: (String) -> String = { it }): String = triggerDescriptions.joinToString(" · ", transform = tr)
}

/** What a routine waits for: `agent`'s id, its `name`, and what the user has to do (`sign_in`, `install`). */
@Serializable data class RoutineSetupNeed(val agent: String, val name: String, val setup: String)

@Serializable data class RoutineRun(
    val id: String, val routineId: String, val botId: String, val status: String,
    val createdAt: Long = 0, val finishedAt: Long? = null, val detail: String? = null,
    /** A retry of a run that failed before acting waits until then. */
    val notBefore: Long? = null,
) {
    val isActive: Boolean get() = status in listOf("pending", "starting", "running", "recovering")
    val label: String get() = when (status) {
        "pending" -> notBefore?.let { retrying(it) } ?: "Queued"; "starting" -> "Starting"; "running" -> "Running"
        "recovering" -> "Resuming after restart"; "failed" -> "Failed"; "interrupted" -> "Interrupted"
        else -> status.replaceFirstChar { it.uppercase() }
    }

    /** A retry waiting until `at` (Unix ms). */
    private fun retrying(at: Long): String {
        if (at <= System.currentTimeMillis()) return "Retrying"
        val time = Instant.ofEpochMilli(at).atZone(ZoneId.systemDefault()).toLocalTime()
        return "Retrying at " + time.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT))
    }
}

/** A deadline a bot set for itself: one later turn in its own chat, then it is gone (iOS `FollowUp`). */
@Serializable data class FollowUp(val id: String, val botId: String, val at: Long, val note: String, val createdAt: Long = 0) {
    /** When it happens, for its row: the time today, the date too on another day, as [locale] writes them. */
    fun line(locale: Locale, now: Long = System.currentTimeMillis(), zone: ZoneId = ZoneId.systemDefault()): String {
        // Due and waiting its turn behind what the bot is doing.
        if (at <= now) return "Follow-up due now"
        val due = Instant.ofEpochMilli(at).atZone(zone)
        val today = due.toLocalDate() == Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
        val format = if (today) DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT)
            else DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT)
        return "Follow-up at " + due.format(format.withLocale(locale))
    }
}

/** `followUps`: the ones still waiting (a host from before them sends none). */
@Serializable data class RoutineListing(val routines: List<Routine>, val runs: List<RoutineRun>, val followUps: List<FollowUp> = emptyList()) {
    /** The row's second line, in `tr`'s language: what's happening now, else when it runs. */
    fun summary(routine: Routine, tr: (String) -> String = { it }): String {
        runs.firstOrNull { it.routineId == routine.id && it.isActive }?.let { return tr(it.label) }
        routine.waitingLine(tr)?.let { return it }
        if (routine.lastError != null) return tr("Schedule needs attention")
        runs.firstOrNull { it.routineId == routine.id }?.takeIf { it.status in listOf("failed", "interrupted") }
            ?.let { return tr("Last run {status}").replace("{status}", tr(it.label).lowercase()) }
        return routine.scheduleLine(tr)
    }
}

/**
 * Whether the editor for `id` ("" sets up a new routine) can open: a routine's waits until it's listed,
 * since a chat link can name one before the first load (or the next poll) and an empty form would save
 * defaults over it.
 */
fun RoutineListing?.canEdit(id: String): Boolean = id.isEmpty() || this?.routines.orEmpty().any { it.id == id }

@Serializable data class RoutineScheduleDraft(
    val kind: String = "cron", val amount: String = "1", val unit: Long = 3600,
    val calendarStyle: String = "daily", val weekday: Int = 1, val selectedDays: List<Int> = emptyList(),
    val monthDay: Int = 1, val minuteStep: Int = 15, val hour: Int = 9, val minute: Int = 0,
    val at: Long = 0, val expression: String = "", val zone: String = "", val original: List<JsonObject> = emptyList(),
) {
    /** The phone edits the `routineRepeats` styles; the host's others open as Custom (the expression already holds their cron). */
    fun forMobileEditor(): RoutineScheduleDraft = copy(calendarStyle = calendarStyle.takeIf { style -> routineRepeats.any { it.first == style } } ?: "custom",
        kind = if (kind in listOf("cron", "webhook")) kind else "keep")

    /**
     * Switches the repeat style; Custom starts from `compiled`, the cron the host made of the current choice,
     * empty while that check is still out (never the cron the routine opened with).
     */
    fun repeating(style: String, compiled: String?): RoutineScheduleDraft = when {
        style == calendarStyle -> this
        style == "custom" -> copy(calendarStyle = style, expression = compiled.orEmpty())
        else -> copy(calendarStyle = style)
    }
}

/** The repeat styles the phone offers for a schedule, in menu order. */
val routineRepeats = listOf("hourly" to "Hourly", "daily" to "Daily", "weekdays" to "Weekdays", "weekly" to "Weekly", "custom" to "Custom")

@Serializable data class RoutineSchedulePreview(
    val draft: RoutineScheduleDraft, val triggers: List<JsonObject>, val summary: String,
    val nextRunAt: Long? = null, val warning: String? = null,
) {
    /** The cron the host compiled, when the schedule is one. */
    val cronExpression: String? get() = triggers.firstOrNull()?.takeIf { it["type"]?.jsonPrimitive?.content == "cron" }
        ?.get("expression")?.jsonPrimitive?.content
}

@Serializable data class RoutineWebhook(val url: String? = null, val needsAccount: Boolean = false, val localUrl: String, val key: String, val connected: Boolean)

enum class TimeoutUnit { Hour, Minute, Second }

/**
 * The timeouts the phones offer (seconds), 1 minute to the host's 24-hour limit; a routine's own other value (one typed
 * on the desktop, or set by the bot) is kept among them, in order. iOS `Routine.timeoutChoices`.
 */
fun routineTimeoutChoices(saved: Long?): List<Long> {
    val presets = listOf(60L, 300L, 600L, 900L, 1800L, 3600L, 7200L, 10800L, 21600L, 43200L, 86400L)
    if (saved == null || saved <= 0 || saved in presets) return presets
    return (presets + saved).sorted()
}

data class RoutineDraft(val id: String? = null, val name: String = "", val instruction: String = "",
    val schedule: RoutineScheduleDraft = RoutineScheduleDraft(), val timeoutSeconds: String = "3600",
    /** The run folder, sent whole each time: null puts it back to the bot's folder. */
    val folder: String? = null) {
    /** The timeout as whole hours, else whole minutes, else seconds; null when it isn't a number (shown as typed). */
    val timeoutParts: Pair<Long, TimeoutUnit>? get() {
        val seconds = timeoutSeconds.toLongOrNull() ?: return null
        return when {
            seconds > 0 && seconds % 3600 == 0L -> seconds / 3600 to TimeoutUnit.Hour
            seconds > 0 && seconds % 60 == 0L -> seconds / 60 to TimeoutUnit.Minute
            else -> seconds to TimeoutUnit.Second
        }
    }

    fun body(botId: String): JsonObject = buildJsonObject {
        put("botId", botId); id?.let { put("id", it) }; put("name", name); put("instruction", instruction)
        put("schedule", WireJson.encodeToJsonElement(schedule)); put("timeoutSeconds", timeoutSeconds)
        put("folder", folder)
    }
}
