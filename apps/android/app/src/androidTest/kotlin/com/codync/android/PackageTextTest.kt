package com.codync.android

import android.content.res.Configuration
import android.os.LocaleList
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.design.AppLanguage
import org.junit.Assert.assertEquals
import org.junit.Test

/** The texts Android reads from the package by itself, for the widget picker and Quick Settings. */
class PackageTextTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    /** What Android shows of them on a phone set to [tag]. */
    private fun shown(text: Int, tag: String): String =
        context.createConfigurationContext(Configuration(context.resources.configuration).apply { setLocales(LocaleList.forLanguageTags(tag)) }).getString(text)

    @Test fun androidNamesTheWidgetsInThePhonesLanguageAsTheAppDoes() {
        assertEquals("用量上限", shown(R.string.usage_limits, "zh-TW"))
        val texts = mapOf(R.string.usage_limits to "Usage limits", R.string.widget_loading to "Open Codync for the latest report.")
        for (tag in listOf("zh-TW", "zh-HK", "zh-Hant-TW", "zh-CN", "zh-SG", "ja-JP", "ko-KR", "fr-CA", "de-AT", "es-MX", "pt-BR", "pt-PT", "ru-RU", "it-CH", "en-GB", "nl-NL")) {
            val phrases = AppLanguageStore.phrases(context, AppLanguage.System, tag)
            for ((text, english) in texts) assertEquals("$tag: $english", phrases[english] ?: english, shown(text, tag))
        }
    }
}
