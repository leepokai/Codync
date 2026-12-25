package com.codync.android.design

import androidx.compose.runtime.Composable
import androidx.compose.runtime.staticCompositionLocalOf

/** Which Chinese writing the interface uses. Traditional is its own table. */
enum class ChineseScript { Hans, Hant }

/** `zh-Hant`, `zh-TW`, `zh-HK` and `zh-MO` read Traditional. Other Chinese locales read Simplified. */
fun systemScript(tag: String): ChineseScript? {
    val id = tag.lowercase().replace('_', '-').substringBefore('.')
    if (!id.startsWith("zh")) return null
    return if (id.contains("hant") || id.contains("-tw") || id.contains("-hk") || id.contains("-mo")) ChineseScript.Hant else ChineseScript.Hans
}

/** The language of this app's own interface. Chats and bots are not translated. `Zh` stays stored as "zh". */
enum class AppLanguage(val stored: String, val title: String) {
    // The menu's order, as on the iPhone: Chinese first, then English and the rest.
    System("system", "Follow system"), Zh("zh", "简体中文"), ZhHant("zh-Hant", "繁體中文"), En("en", "English"),
    // interface-text-ok: each language by its own name, whatever the app's
    Ja("ja", "日本語"), Ko("ko", "한국어"), Fr("fr", "Français"), De("de", "Deutsch"), Es("es", "Español"), PtBr("pt-BR", "Português (Brasil)"), Ru("ru", "Русский"), It("it", "Italiano");

    fun resolved(systemTag: String): AppLanguage {
        if (this != System) return this
        val base = systemTag.lowercase().replace('_', '-').substringBefore('-').substringBefore('.')
        if (base == "zh") return if (systemScript(systemTag) == ChineseScript.Hant) ZhHant else Zh
        if (base == "pt") return PtBr
        return entries.firstOrNull { it != System && it.stored == base } ?: En
    }

    /** The BCP 47 tag of this language's catalog and formats (`Zh` is Simplified). */
    val tag: String get() = if (this == Zh) "zh-Hans" else stored

    fun usesChinese(systemIsChinese: Boolean): Boolean = this == Zh || this == ZhHant || (this == System && systemIsChinese)

    fun resolvedScript(systemTag: String): ChineseScript? = when (resolved(systemTag)) {
        Zh -> ChineseScript.Hans
        ZhHant -> ChineseScript.Hant
        else -> null
    }

    companion object {
        fun fromStored(raw: String?): AppLanguage = if (raw == "zh-Hans") Zh else entries.firstOrNull { it.stored == raw } ?: System
        fun stored(language: AppLanguage): String = language.stored
        fun menuTitle(language: AppLanguage, preference: AppLanguage, systemIsChinese: Boolean, phrases: Map<String, String>): String =
            if (language == System) phrases["Follow system"] ?: "Follow system" else language.title
    }
}

/** One piece of a phrase key such as "Runs the official installer on {name}." */
private data class Piece(val literal: String?, val token: String?)

/** A phrase with places; [literal] is how much text it has of its own, [several] whether that has several lines. */
private data class Template(val key: String, val pieces: List<Piece>, val literal: Int) {
    val several = '\n' in key
}

/**
 * A sentence the host or a view already filled in, matched back to its `{token}` phrase.
 * Only app-owned hints recurse; names and free text stay as written.
 */
private val templateLock = Any()
private var cachedKey: Map<String, String>? = null
private var cachedTemplates: List<Template> = emptyList()

/** Parsed once per phrase-table instance. Callers keep one map for the process. */
private fun templates(phrases: Map<String, String>): List<Template> {
    synchronized(templateLock) {
        if (cachedKey === phrases) return cachedTemplates
    }
    val built = phrases.keys.mapNotNull { key ->
        val pieces = parseTemplate(key) ?: return@mapNotNull null
        val literal = pieces.sumOf { it.literal?.length ?: 0 }
        if (literal < 6) null else Template(key, pieces, literal)
    }.sortedWith(compareByDescending<Template> { it.literal }.thenByDescending { it.key.length })
    synchronized(templateLock) {
        cachedKey = phrases
        cachedTemplates = built
    }
    return built
}

/**
 * A text's own phrase, or the `{token}` phrase the host or a view filled in to make it. Only a phrase of several lines
 * makes a text of several: what follows any other on the next line is another sentence.
 */
private fun whole(text: String, phrases: Map<String, String>, depth: Int): String? {
    phrases[text]?.let { return it }
    if (depth == 3) return null
    val several = '\n' in text
    return templates(phrases).firstNotNullOfOrNull { template ->
        phrases[template.key].takeIf { template.several == several }?.let { fill(text, template.pieces, it, phrases, depth) }
    }
}

/** How many lines of a text are looked up one by one: what has more is an agent's words or a program's output. */
private const val LINES = 40

/**
 * The phrase of a text: its own, or its lines' one by one, until a phrase of several lines has all that is left
 * (`Instructions:\n{text}`). What fills an app-owned slot is looked up the same way, two slots deep ([depth]).
 */
private fun phrase(text: String, phrases: Map<String, String>, depth: Int = 0): String? {
    val shown = mutableListOf<String>()
    var known = false
    var rest = text
    while (true) {
        val left = whole(rest, phrases, depth)
        val end = if (left == null && shown.size < LINES) rest.indexOf('\n') else -1
        if (end < 0) return if (known || left != null) (shown + (left ?: rest)).joinToString("\n") else null
        val line = rest.substring(0, end)
        val said = whole(line, phrases, depth)
        known = known || said != null
        shown.add(said ?: line)
        rest = rest.substring(end + 1)
    }
}

/** What fills an app-owned slot: a list of phrases is translated item by item ("Name, Model"), anything else as a text. */
private fun slot(value: String, phrases: Map<String, String>, depth: Int): String? {
    for (separator in listOf("; ", ", ").filter { it in value }) {
        val items = value.split(separator)
        val said = mutableListOf<String>()
        // The first that is no phrase ends it: a long text of someone's is no list.
        if (items.all { item -> whole(item, phrases, depth)?.let(said::add) == true }) return said.joinToString(separator)
    }
    return phrase(value, phrases, depth)
}

/** `{name}` and the same shape. A `{` that is not a slot makes the key unusable as a template. */
private fun parseTemplate(template: String): List<Piece>? {
    val pieces = mutableListOf<Piece>()
    var rest = template
    while (rest.contains('{')) {
        val open = rest.indexOf('{')
        if (open > 0) pieces.add(Piece(rest.substring(0, open), null))
        val close = rest.indexOf('}', open)
        if (close < 0) return null
        val token = rest.substring(open, close + 1)
        val name = token.substring(1, token.length - 1)
        if (name.isEmpty() || name.any { !it.isLetterOrDigit() } || pieces.lastOrNull()?.token != null) return null
        pieces.add(Piece(null, token))
        rest = rest.substring(close + 1)
    }
    if (rest.isNotEmpty()) pieces.add(Piece(rest, null))
    return if (pieces.any { it.token != null }) pieces else null
}

private val localizableSlots = setOf("{hint}", "{error}", "{setup}", "{kind}", "{when}", "{status}", "{reason}", "{shortcut}", "{changes}", "{tool}")
/** Slots that only ever hold a number, so free text ("…the host service isn't installed") never fills "{count} installed". */
private val numericSlots = setOf("{count}", "{unread}", "{cap}")
private val number = Regex("[\\d,.]+")
/** A version slot holds only a version ("2.47.0", "2.47.0-dev"), so "You have reached your limit." never fills "You have {version}.". */
private val versionShape = Regex("\\d+(\\.\\d+)*(-[\\w.]+)?")
private val placeholder = Regex("\\{[A-Za-z0-9]+\\}")

private fun fill(text: String, pieces: List<Piece>, translation: String, phrases: Map<String, String>, depth: Int): String? {
    var pos = 0
    val caps = linkedMapOf<String, String>()
    for ((index, piece) in pieces.withIndex()) {
        val literal = piece.literal
        if (literal != null) {
            if (!text.startsWith(literal, pos)) return null
            pos += literal.length
            continue
        }
        val token = piece.token ?: return null
        val next = pieces.getOrNull(index + 1)?.literal
        val end = if (next == null) text.length else text.indexOf(next, pos)
        if (end < 0 || end == pos) return null
        val value = text.substring(pos, end)
        if (token in numericSlots && !number.matches(value)) return null
        if (token == "{version}" && !versionShape.matches(value)) return null
        caps[token] = value
        pos = end
    }
    if (pos != text.length) return null
    val values = caps.mapValues { (token, value) ->
        // Only app-owned UI slots translate recursively; names and free text stay verbatim.
        if (token in localizableSlots) slot(value, phrases, depth + 1) ?: value else value
    }
    return placeholder.replace(translation) { match -> values[match.value] ?: match.value }
}

fun translate(text: String, preference: AppLanguage, systemIsChinese: Boolean, phrases: Map<String, String>): String {
    if (preference == AppLanguage.En || (preference == AppLanguage.System && !systemIsChinese)) return text
    phrase(text, phrases)?.let { return it }
    val trimmed = text.trim()
    return if (trimmed == text) text else phrase(trimmed, phrases) ?: text
}

/** Defaults keep source strings, so a test that doesn't provide a language stays in English. */
val LocalAppLanguage = staticCompositionLocalOf { AppLanguage.System }
val LocalSystemTag = staticCompositionLocalOf { "en" }
val LocalSystemChinese = staticCompositionLocalOf { false }
val LocalPhrases = staticCompositionLocalOf { emptyMap<String, String>() }
val LocalSetAppLanguage = staticCompositionLocalOf<(AppLanguage) -> Unit> { {} }

@Composable fun tr(text: String): String = translator()(text)

/** The app language as a [java.util.Locale], for dates and units ([AppFormat]): the system's own when the app shows that language, else the chosen one with the system's region. */
@Composable fun appLocale(): java.util.Locale = LocalAppLanguage.current.locale(LocalSystemTag.current)

/** [appLocale] where nothing is composed, on a phone whose language is [system]. */
fun AppLanguage.locale(system: String): java.util.Locale {
    val language = resolved(system)
    val systemLocale = java.util.Locale.forLanguageTag(system)
    val speaksIt = language == AppLanguage.System.resolved(system) && systemLocale.language == language.tag.substringBefore('-')
    if (speaksIt) return systemLocale
    val chosen = java.util.Locale.forLanguageTag(language.tag)
    return java.util.Locale.Builder().setLocale(chosen).setRegion(chosen.country.ifEmpty { systemLocale.country }).build()
}

/** [tr] as a function, for code that translates outside composition (a template filled in later). */
@Composable fun translator(): (String) -> String {
    val language = LocalAppLanguage.current.resolved(LocalSystemTag.current)
    val (chinese, phrases) = LocalSystemChinese.current to LocalPhrases.current
    return { translate(it, language, chinese, phrases) }
}
