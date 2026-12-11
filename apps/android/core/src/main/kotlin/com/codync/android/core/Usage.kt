package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.decodeFromJsonElement
import java.time.Instant
import java.time.MonthDay
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/** An agent the Usage screen can show or hide. The host keeps the choice, so every app follows it. */
@Serializable data class UsageService(val id: String, val name: String, val shown: Boolean = false, val registry: String? = null) {
    /** What a mascot needs of an agent that may have no reading. */
    val provider: UsageProvider get() = UsageProvider(id, name, registry = registry)
}

/** `services` is absent from a host older than the chooser. */
@Serializable data class UsageReport(val providers: List<UsageProvider> = emptyList(), val services: List<UsageService> = emptyList()) {
    /** The agents in [order], a move still on its way to the host; any it doesn't name follow in the host's order. */
    fun servicesIn(order: List<String>?): List<UsageService> {
        if (order == null) return services
        return order.mapNotNull { id -> services.firstOrNull { it.id == id } } + services.filter { it.id !in order }
    }

    /** On, with no windows on any of its logins: signed out, nothing to report, or not read yet. */
    fun hasNoReading(service: UsageService): Boolean =
        service.shown && providers.none { it.id == service.id && it.logins.any { login -> login.windows.isNotEmpty() } }

    /** The reading of [agent]'s login [profile] (null: its default login), and the agent: what a thread on it may still
     *  use of its plan (iOS `Usage.login(agent:profile:)`). Null when the host shows no reading for that agent. */
    fun login(agent: String, profile: String?): Pair<UsageProvider, UsageLogin>? {
        val provider = providers.firstOrNull { it.id == agent || it.registry == agent } ?: return null
        return provider.logins.firstOrNull { it.id == profile }?.let { provider to it }
    }

    companion object { fun decode(value: JsonElement): UsageReport = WireJson.decodeFromJsonElement(value) }
}

@Serializable data class UsageProvider(val id: String, val name: String, val windows: List<UsageWindow> = emptyList(),
    val source: String = "", val updatedAt: Long? = null,
    /** Since when the default login's checks fail, which leaves [windows] from before. Null while they work. */
    val failedAt: Long? = null,
    /** The agent's ACP registry id, which its logo goes by. Absent from a host that doesn't name it. */
    val registry: String? = null,
    /** What the default login is called, when the host knows; only sent beside [loginProfiles]. */
    val defaultLoginProfile: String? = null,
    /** The agent's other logins, each with its own reading. Empty for an agent with one login. */
    val loginProfiles: List<UsageLoginProfile> = emptyList()) {
    /** The agent's logins, the default first ([windows] are its reading); one when it has no login profiles. */
    val logins: List<UsageLogin> get() =
        listOf(UsageLogin(null, defaultLoginProfile, windows, failedAt)) + loginProfiles.map { UsageLogin(it.id, it.name, it.windows, it.failedAt) }
    /** The login nearest a limit, which the widgets and summaries show; the default when none has a limit. */
    val tightestLogin: UsageLogin get() = logins.maxBy { it.tightest?.percent ?: -1.0 }
    val limits: List<UsageWindow> get() = tightestLogin.limits
    val tightest: UsageWindow? get() = tightestLogin.tightest
}

/** A login profile's reading; no [windows] until the host has read it. */
@Serializable data class UsageLoginProfile(val id: String, val name: String, val windows: List<UsageWindow> = emptyList(), val updatedAt: Long? = null,
    /** Since when its checks fail, which leaves [windows] from before. Null while they work. */
    val failedAt: Long? = null)

/** One of an agent's logins and what it has used. The default login has no [id], and a [name] only when the host knows it. */
data class UsageLogin(val id: String?, val name: String?, val windows: List<UsageWindow>, val failedAt: Long? = null) {
    /** Shown, but not current: its last check failed. One with nothing read says "No reading yet" instead. */
    val isOutOfDate: Boolean get() = failedAt != null && windows.isNotEmpty()
    /** The plan windows: a note (a window with text) is never a limit. */
    val limits: List<UsageWindow> get() = windows.filter { it.text.isNullOrBlank() }
    val tightest: UsageWindow? get() = limits.filter { it.percent?.isFinite() == true }.maxByOrNull { requireNotNull(it.percent) }
}

/** "Session" for the 5-hour window, "Opus" for "Weekly · Opus", else the label: a plan window as the Usage tab and a
 *  thread's ring name it. */
fun windowTitle(label: String): String = when {
    label == "5-hour" -> "Session"
    " · " in label -> label.substringAfter(" · ")
    else -> label
}

@Serializable data class UsageWindow(val id: String, val label: String, val percent: Double? = null,
    val resetsAt: Long? = null, val resetsText: String? = null, val text: String? = null) {
    val reportedPercent: Double? get() = percent?.takeIf { it.isFinite() }
    val remainingPercent: Double? get() = reportedPercent?.let { (100.0 - it).coerceIn(0.0, 100.0) }
    val barFraction: Float? get() = remainingPercent?.div(100)?.toFloat()

    /** When the window resets: `resetsAt`, or Claude Code's text read as a date. */
    fun resetDate(now: Long = System.currentTimeMillis()): Long? = resetsAt?.takeIf { it > 0 } ?: resetsText?.let { parseReset(it, now) }

    companion object {
        private val claudeReset = Regex("""^(?:(\w{3} \d{1,2}) at )?(\d{1,2})(?::(\d{2}))?(am|pm)(?: \(([^)]+)\))?$""")

        /**
         * Claude Code's text: "Sep 26 at 12pm (Asia/Taipei)", "Sep 25 at 7:30pm (Asia/Taipei)", or just
         * "7:30pm (…)". The year isn't given: the next such date from `now` (CodyncKit `parseReset`).
         */
        fun parseReset(text: String, now: Long = System.currentTimeMillis()): Long? {
            val match = claudeReset.matchEntire(text) ?: return null
            val (day, hour12, minute, half, zoneId) = match.destructured
            val zone = zoneId.takeIf(String::isNotEmpty)?.let { runCatching { ZoneId.of(it) }.getOrNull() } ?: ZoneId.systemDefault()
            val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
            val date = if (day.isEmpty()) today else runCatching {
                MonthDay.parse(day, DateTimeFormatter.ofPattern("MMM d", Locale.US)).atYear(today.year)
            }.getOrNull() ?: return null
            val hour = (hour12.toIntOrNull() ?: return null) % 12 + if (half == "pm") 12 else 0
            var at = date.atTime(hour, minute.toIntOrNull() ?: 0).atZone(zone)
            // Past by more than a day: it means next year (or tomorrow, for a bare time).
            val millis = at.toInstant().toEpochMilli()
            if (millis < now - 86_400_000 || (day.isEmpty() && millis < now)) at = if (day.isEmpty()) at.plusDays(1) else at.plusYears(1)
            return at.toInstant().toEpochMilli()
        }
    }
}
