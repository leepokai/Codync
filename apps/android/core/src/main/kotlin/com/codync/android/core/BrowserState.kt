package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

/** The browser bots of a computer get (`hello.browser`, then the `browser` event): whether it can have one there, and how its
 *  download goes, once for all of them (iOS `BrowserState`). */
@Serializable data class BrowserState(val supported: Boolean, val setup: Setup, val open: List<Tab> = emptyList()) {
    @Serializable data class Tab(val botId: String, val site: String? = null, val control: String, val asks: Boolean)
    /** [state] is `missing`, `downloading`, `ready` or `failed`; [text] says why it failed, in the computer's words (English, a phrase of the catalogs). */
    @Serializable data class Setup(val state: String, val percent: Int? = null, val text: String? = null)

    val downloading: Int? get() = if (setup.state == "downloading") setup.percent ?: 0 else null
    val failure: String? get() = if (setup.state == "failed") setup.text ?: "The browser didn't start." else null

    /** What the switch gives, or why it can't be turned on, through [tr]. */
    fun note(tr: (String) -> String): String {
        if (!supported) return tr("There's no browser for this kind of computer.")
        val gives = tr("A browser of its own for this bot, with its own sign-ins. Yours is never touched.")
        return if (setup.state == "missing") gives + " " + tr("The first time, this computer downloads it (about 230 MB).") else gives
    }

    companion object {
        /** Null for one this app can't read, or an older host's, which has none. */
        fun decode(value: JsonElement?): BrowserState? = runCatching { value?.let { WireJson.decodeFromJsonElement(serializer(), it) } }.getOrNull()
    }
}
