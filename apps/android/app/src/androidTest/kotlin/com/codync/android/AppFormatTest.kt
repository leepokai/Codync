package com.codync.android

import android.icu.text.DisplayContext
import android.provider.Settings
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.design.AppFormat
import com.codync.android.design.AppLanguage
import com.codync.android.design.locale
import com.codync.android.design.translate
import java.time.Instant
import java.time.temporal.ChronoUnit
import java.util.Locale
import java.util.TimeZone
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

private const val DAY = 86_400_000L

/** What Android writes for the app when the app's language isn't the phone's. */
class AppFormatTest {
    private val zone = TimeZone.getDefault()
    private val phones = Locale.getDefault()

    @Before fun oneTimeZone() = TimeZone.setDefault(TimeZone.getTimeZone("UTC"))
    @After fun thePhonesAgain() {
        TimeZone.setDefault(zone)
        Locale.setDefault(phones)
    }

    /** In the app's [language] on a [phone]. */
    private fun format(language: AppLanguage, phone: Locale = Locale.US): AppFormat {
        Locale.setDefault(phone)
        val phrases = AppLanguageStore.phrases(InstrumentationRegistry.getInstrumentation().targetContext, language)
        return AppFormat(language.locale(phone.toLanguageTag())) { translate(it, language, false, phrases) }
    }

    /** Spaces differ between versions of Android. */
    private fun String.bare() = filterNot { it.isWhitespace() || it == '\u00a0' || it == '\u202f' }

    @Test fun datesTimesAndLengthsAreInTheAppsLanguage() {
        val at = Instant.parse("2026-10-20T12:45:00Z").toEpochMilli()
        val now = System.currentTimeMillis()
        val written = { f: AppFormat -> listOf(f.date(at), f.time(at), f.dateTime(at), f.ago(now), f.ago(now - 5 * 60_000), f.ago(now - DAY - 60_000), f.length(45), f.length(185), f.length(7500)).map { it.bare() } }
        assertEquals(listOf("Oct20,2026", "12:45PM", "Oct20,202612:45PM", "Now", "5minutesago", "Yesterday", "45s", "3m5s", "2h5m"), written(format(AppLanguage.En)))
        assertEquals(listOf("2026年10月20日", "下午12:45", "2026年10月20日下午12:45", "現在", "5分鐘前", "昨天", "45秒", "3分鐘5秒", "2小時5分鐘"), written(format(AppLanguage.ZhHant)))
    }

    @Test fun aRelativeTimeInsideASentenceStartsInLowerCase() {
        val now = System.currentTimeMillis()
        val inside = { at: Long -> format(AppLanguage.En).ago(at, DisplayContext.CAPITALIZATION_FOR_MIDDLE_OF_SENTENCE) }
        assertEquals(listOf("now", "yesterday"), listOf(inside(now), inside(now - DAY - 60_000)))
    }

    /** Android's own setting, whichever way the phone that runs this has it. */
    @Test fun aTimeKeepsThePhonesClock() {
        val resolver = InstrumentationRegistry.getInstrumentation().targetContext.contentResolver
        val of24Hours = Settings.System.getString(resolver, Settings.System.TIME_12_24) == "24"
        val at = Instant.parse("2026-10-20T15:45:00Z").toEpochMilli()
        assertEquals(if (of24Hours) "15:45" else "3:45PM", format(AppLanguage.En).time(at).bare())
        assertEquals(if (of24Hours) "2026年10月20日15:45" else "2026年10月20日下午3:45", format(AppLanguage.ZhHant).dateTime(at).bare())
    }

    @Test fun aLanguageThatIsNotThePhonesKeepsThePhonesClock() {
        val at = Instant.parse("2026-10-20T15:45:00Z").toEpochMilli()
        // Set to neither 12 nor 24 hours, a phone counts as its language does.
        val set = Settings.System.getString(InstrumentationRegistry.getInstrumentation().targetContext.contentResolver, Settings.System.TIME_12_24)
        assertEquals(if (set == "12") "3:45PM" else "15:45", format(AppLanguage.En, Locale.GERMANY).time(at).bare())
        assertEquals(if (set == "24") "15:45" else "3:45PM", format(AppLanguage.De).time(at).bare())
    }

    @Test fun daysAgoAreCountedAsTheCalendarDoes() {
        val lateTwoDaysAgo = Instant.now().truncatedTo(ChronoUnit.DAYS).toEpochMilli() - DAY - 60_000
        assertEquals("2daysago", format(AppLanguage.En).ago(lateTwoDaysAgo).bare())
    }

    @Test fun aStampNamesTheDayInTheAppsLanguage() {
        val now = System.currentTimeMillis()
        val format = format(AppLanguage.ZhHant)
        assertEquals("昨天", format.day(now - 86_400_000))
        assertEquals("昨天" + format.time(now - 86_400_000).bare(), format.separator(now - 86_400_000).bare())
        assertEquals("今天" + format.time(now).bare(), format.separator(now).bare())
        assertEquals("the weekday in the app's language", true, format.day(now - 3 * 86_400_000L).startsWith("星期"))
    }
}
