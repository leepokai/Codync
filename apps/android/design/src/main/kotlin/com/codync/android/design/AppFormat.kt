package com.codync.android.design

import android.icu.text.DisplayContext
import android.icu.text.MeasureFormat
import android.icu.text.RelativeDateTimeFormatter
import android.icu.text.RelativeDateTimeFormatter.AbsoluteUnit
import android.icu.text.RelativeDateTimeFormatter.Direction
import android.icu.text.RelativeDateTimeFormatter.RelativeUnit
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import android.icu.util.ULocale
import android.text.format.DateFormat
import androidx.compose.runtime.Composable
import java.text.SimpleDateFormat
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.temporal.ChronoUnit
import java.util.Locale

/**
 * What the system writes for the app (dates, times), in the app's own language: left to itself it writes them in the
 * phone's, so everything it writes names a locale (`app-format`, tools/repo-lint.mjs). As iOS's `AppFormat` and
 * `RelativeTime`.
 */
class AppFormat(private val locale: Locale, private val tr: (String) -> String) {
    private fun at(milliseconds: Long): ZonedDateTime = Instant.ofEpochMilli(milliseconds).atZone(ZoneId.systemDefault())
    private fun written(day: ZonedDateTime, skeleton: String) = day.format(DateTimeFormatter.ofPattern(DateFormat.getBestDateTimePattern(locale, skeleton), locale))
    private fun monthDay(day: ZonedDateTime) = written(day, "MMMd")

    /** 3:45 PM, or 15:45 where the phone's own clock says so: by its setting, else by its language, neither of which `java.time` knows. */
    fun time(milliseconds: Long): String {
        // app-format-ok: not shown, only asked whether the phone counts 24 hours.
        val phones = java.text.DateFormat.getTimeInstance(java.text.DateFormat.SHORT, Locale.getDefault()) as SimpleDateFormat
        // A narrow space that never breaks: the system's pattern has an ordinary one, and "3:45" and "PM" stay on one line.
        return written(at(milliseconds), if (phones.toPattern().any { it in "Hk" }) "Hm" else "hm").replace(' ', '\u202f')
    }

    /** Oct 20, 2026 */
    fun date(milliseconds: Long): String = at(milliseconds).format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale))

    /** Oct 20, 2026 3:45 PM */
    fun dateTime(milliseconds: Long): String = date(milliseconds) + " " + time(milliseconds)

    /** Roster stamp: 3:45 AM · Yesterday · Wednesday · Sep 16. */
    fun day(milliseconds: Long): String {
        val day = at(milliseconds)
        val today = LocalDate.now()
        return when {
            day.toLocalDate() == today -> time(milliseconds)
            day.toLocalDate() == today.minusDays(1) -> tr("Yesterday")
            System.currentTimeMillis() - milliseconds < 6 * 86_400_000L -> written(day, "EEEE")
            else -> monthDay(day)
        }
    }

    /** When something ahead happens: 3:00 PM today, Tue 3:00 PM another day. */
    fun clock(milliseconds: Long): String {
        val day = at(milliseconds)
        return if (day.toLocalDate() == LocalDate.now()) time(milliseconds) else written(day, "EEE") + " " + time(milliseconds)
    }

    /** Chat separator: Today 3:27 AM · Yesterday 5:20 PM · Sep 16 9:02 AM. */
    fun separator(milliseconds: Long): String {
        val day = at(milliseconds)
        val today = LocalDate.now()
        val name = when (day.toLocalDate()) {
            today -> tr("Today")
            today.minusDays(1) -> tr("Yesterday")
            else -> monthDay(day)
        }
        return name + " " + time(milliseconds)
    }

    /** 5 minutes ago, Yesterday; after a week, the date. [place]: where in its sentence it stands (English: "yesterday" inside one). */
    fun ago(milliseconds: Long, place: DisplayContext = DisplayContext.CAPITALIZATION_FOR_BEGINNING_OF_SENTENCE): String {
        val words = RelativeDateTimeFormatter.getInstance(ULocale.forLocale(locale), null, RelativeDateTimeFormatter.Style.LONG, place)
        val minutes = maxOf(0L, System.currentTimeMillis() - milliseconds) / 60_000
        // As the calendar counts: 46 hours can be two days ago.
        val days = if (minutes < 24 * 60) 0 else ChronoUnit.DAYS.between(at(milliseconds).toLocalDate(), LocalDate.now())
        fun past(amount: Long, unit: RelativeUnit) = words.format(amount.toDouble(), Direction.LAST, unit)
        return when {
            minutes < 1 -> words.format(Direction.PLAIN, AbsoluteUnit.NOW)
            minutes < 60 -> past(minutes, RelativeUnit.MINUTES)
            days < 1 -> past(minutes / 60, RelativeUnit.HOURS)
            days < 2 -> words.format(Direction.LAST, AbsoluteUnit.DAY)
            days < 7 -> past(days, RelativeUnit.DAYS)
            else -> date(milliseconds)
        }
    }

    /** How long something took: 45s, 3m 5s, 2h 5m. */
    fun length(seconds: Long): String {
        val units = if (seconds < 3600) listOf(seconds / 60 to MeasureUnit.MINUTE, seconds % 60 to MeasureUnit.SECOND)
            else listOf(seconds / 3600 to MeasureUnit.HOUR, seconds / 60 % 60 to MeasureUnit.MINUTE)
        val measures = units.filter { it.first > 0 }.ifEmpty { units.takeLast(1) }.map { (amount, unit) -> Measure(amount, unit) }
        return MeasureFormat.getInstance(locale, MeasureFormat.FormatWidth.NARROW).formatMeasures(*measures.toTypedArray())
    }
}

@Composable fun appFormat(): AppFormat = AppFormat(appLocale(), translator())
