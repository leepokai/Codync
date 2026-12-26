package com.codync.android

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import com.codync.android.design.AppLanguage
import com.codync.android.design.LocalAppLanguage
import com.codync.android.design.LocalPhrases
import com.codync.android.design.LocalSetAppLanguage
import com.codync.android.design.LocalSystemChinese
import com.codync.android.design.LocalSystemTag
import com.codync.android.design.locale
import com.codync.android.design.systemScript
import com.codync.android.design.translate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** Device preference and the canonical catalogs shared with the other clients. */
internal object AppLanguageStore {
    private const val KEY = "appLanguage"
    private val catalogs = mutableMapOf<AppLanguage, Map<String, String>>()
    private fun prefs(context: Context) = context.getSharedPreferences("codync-language", Context.MODE_PRIVATE)
    /** This launch's own language (the launch intent's `appLanguage` extra), as the iPhone's `-appLanguage` argument: never saved. */
    @Volatile private var launchLanguage: AppLanguage? = null

    fun get(context: Context): AppLanguage = launchLanguage ?: AppLanguage.fromStored(prefs(context).getString(KEY, null))

    /** The language a launch asks for (`zh-Hant`, `it`, …), for as long as this process runs. */
    fun launch(stored: String) {
        launchLanguage = AppLanguage.fromStored(stored)
    }

    fun set(context: Context, language: AppLanguage) {
        launchLanguage = null
        prefs(context).edit().putString(KEY, language.stored).apply()
        WidgetStore.refreshLanguage()
    }

    fun phrases(context: Context, language: AppLanguage = get(context), systemTag: String = java.util.Locale.getDefault().toLanguageTag()): Map<String, String> {
        val resolved = language.resolved(systemTag)
        if (resolved == AppLanguage.En) return emptyMap()
        synchronized(catalogs) {
            catalogs[resolved]?.let { return it }
            val name = resolved.tag
            return try {
                val text = context.assets.open("$name.json").bufferedReader().use { it.readText() }
                val parsed = Json.parseToJsonElement(text).jsonObject.mapValues { (_, value) -> value.jsonPrimitive.content }
                val table = if (resolved == AppLanguage.ZhHant) phrases(context, AppLanguage.Zh) + parsed else parsed
                catalogs[resolved] = table
                table
            } catch (error: Exception) {
                android.util.Log.e("Codync", "$name phrases failed to load", error)
                emptyMap()
            }
        }
    }
}

private val Context.systemTag: String get() = resources.configuration.locales[0].toLanguageTag()

/** The language the app shows now, the phone's own when it follows that. */
internal fun Context.appLanguage(): AppLanguage = AppLanguageStore.get(this).resolved(systemTag)

/** The locale of the app's language where no screen of the app gives it (`appLocale()` there). */
internal val Context.appLocale: java.util.Locale get() = AppLanguageStore.get(this).locale(systemTag)

/** [text] in the app's language where no screen of the app gives it (`tr` there): a notification, a widget, a tile. */
internal fun Context.translated(text: String): String {
    val language = appLanguage()
    return translate(text, language, language.usesChinese(false), AppLanguageStore.phrases(this, language))
}

/** Gives a screen the app's language, for its `tr`; every activity's content goes in one. */
@Composable internal fun AppLanguageProvider(content: @Composable () -> Unit) {
    val context = LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    var language by remember { mutableStateOf(AppLanguageStore.get(context)) }
    val systemTag = LocalConfiguration.current.locales[0].toLanguageTag()
    val phrases = remember(language, systemTag) { AppLanguageStore.phrases(context, language, systemTag) }
    val systemChinese = remember(systemTag) { systemScript(systemTag) != null }
    CompositionLocalProvider(
        LocalAppLanguage provides language,
        LocalSystemChinese provides systemChinese,
        LocalSystemTag provides systemTag,
        LocalPhrases provides phrases,
        LocalSetAppLanguage provides { next ->
            language = next
            AppLanguageStore.set(context, next)
            scope.launch {
                withContext(Dispatchers.IO) { LiveShortcut.relabel(context) }
                try { CodyncWidgets.update(context) }
                catch (cancelled: CancellationException) { throw cancelled }
                catch (error: Exception) { android.util.Log.w("Codync", "Could not refresh widget language", error) }
            }
        },
        content = content,
    )
}
