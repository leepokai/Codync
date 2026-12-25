package com.codync.android

import android.icu.text.DisplayContext
import android.provider.Settings
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.design.AppFormat
import com.codync.android.design.AppLanguage
import com.codync.android.design.locale
import com.codync.android.design.translate
import java.time.Instant
import java.util.TimeZone
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

/** What Android writes for the app when the app's language isn't the phone's. */
class AppFormatTest {
    private val zone = TimeZone.getDefault()

    @Before fun oneTimeZone() = TimeZone.setDefault(TimeZone.getTimeZone("UTC"))
    @After fun thePhonesAgain() = TimeZone.setDefault(zone)

    /** In the app's [language] on an American phone. */
    private fun format(language: AppLanguage): AppFormat {
        val phrases = AppLanguageStore.phrases(InstrumentationRegistry.getInstrumentation().targetContext, language)
        return AppFormat(language.locale("en-US")) { translate(it, language, false, phrases) }
    }

    /** Spaces differ between versions of Android. */
    private fun String.bare() = filterNot { it.isWhitespace() || it == '\u00a0' || it == '\u202f' }

    @Test fun datesTimesAndLengthsAreInTheAppsLanguage() {
        val at = Instant.parse("2026-10-20T12:45:00Z").toEpochMilli()
        val now = System.currentTimeMillis()
        val written = { f: AppFormat -> listOf(f.date(at), f.time(at), f.dateTime(at), f.ago(now), f.ago(now - 5 * 60_000), f.ago(now - 26 * 3_600_000), f.length(45), f.length(185), f.length(7500)).map { it.bare() } }
        assertEquals(listOf("Oct20,2026", "12:45PM", "Oct20,202612:45PM", "Now", "5minutesago", "Yesterday", "45s", "3m5s", "2h5m"), written(format(AppLanguage.En)))
        assertEquals(listOf("2026年10月20日", "下午12:45", "2026年10月20日下午12:45", "現在", "5分鐘前", "昨天", "45秒", "3分鐘5秒", "2小時5分鐘"), written(format(AppLanguage.ZhHant)))
    }

    @Test fun aRelativeTimeInsideASentenceStartsInLowerCase() {
        val now = System.currentTimeMillis()
        val inside = { at: Long -> format(AppLanguage.En).ago(at, DisplayContext.CAPITALIZATION_FOR_MIDDLE_OF_SENTENCE) }
        assertEquals(listOf("now", "yesterday"), listOf(inside(now), inside(now - 26 * 3_600_000)))
    }

    /** Android's own setting, whichever way the phone that runs this has it. */
    @Test fun aTimeKeepsThePhonesClock() {
        val resolver = InstrumentationRegistry.getInstrumentation().targetContext.contentResolver
        val of24Hours = Settings.System.getString(resolver, Settings.System.TIME_12_24) == "24"
        val at = Instant.parse("2026-10-20T15:45:00Z").toEpochMilli()
        assertEquals(if (of24Hours) "15:45" else "3:45PM", format(AppLanguage.En).time(at).bare())
        assertEquals(if (of24Hours) "2026年10月20日15:45" else "2026年10月20日下午3:45", format(AppLanguage.ZhHant).dateTime(at).bare())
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
