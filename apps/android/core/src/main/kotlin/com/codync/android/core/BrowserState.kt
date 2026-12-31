package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

/** The browser bots of a computer get (`hello.browser`, then the `browser` event): whether it can have one there, and how its
 *  download goes, once for all of them (iOS `BrowserState`). */
@Serializable data class BrowserState(val supported: Boolean, val setup: Setup, val open: List<Open> = emptyList(),
    val preferences: Preferences? = null) {
    @Serializable data class Preferences(val idleMinutes: Int, val mutedBots: List<String>)

    /** [state] is `missing`, `downloading`, `ready` or `failed`; [text] says why it failed, in the computer's words (English, a phrase of the catalogs). */
    @Serializable data class Setup(val state: String, val percent: Int? = null, val text: String? = null)

    /** One conversation's tabs in its bot's browser: [botId] is the chat or thread, [site] the one in front (null: a blank page), [control]
     *  who has it (`bot`, `user`, or `elsewhere`: the user, in another conversation of the bot), and [asks] that the bot asked
     *  the user to do something there. */
    @Serializable data class Open(val botId: String, val site: String? = null, val control: String, val asks: Boolean = false,
        val ownerId: String? = null, val instance: String? = null) {
        val mine: Boolean get() = control == "user"
        val needsYou: Boolean get() = asks && !mine

        /** What the capsule over the message box says, through [tr]. */
        fun label(tr: (String) -> String): String {
            val site = site ?: tr("Blank page")
            return if (mine) "$site · ${tr("Taken over")}" else if (needsYou) "$site · ${tr("Needs you")}" else site
        }
    }

    val downloading: Int? get() = if (setup.state == "downloading") setup.percent ?: 0 else null
    val failure: String? get() = if (setup.state == "failed") setup.text ?: "The browser didn't start." else null

    /** What the switch gives, or why it can't be turned on, through [tr]. */
    fun note(tr: (String) -> String): String {
        if (!supported) return tr("There's no browser for this kind of computer.")
        val gives = tr("A browser of its own for this bot, with its own sign-ins. Yours is never touched.")
        return if (setup.state == "missing") gives + " " + tr("The first time, this computer downloads it (about 230 MB).") else gives
    }

    companion object {
        /** What the view says of who has the browser of the bot [name] ([Open.control]), through [tr]. */
        fun controlNote(control: String, name: String, tr: (String) -> String): String = fill(tr(when (control) {
            "user" -> "You have it. {name} waits until you hand it back."
            "elsewhere" -> "{name} is controlled elsewhere. Hand back there first or wait five minutes after leaving."
            else -> "{name} is using it. Take over to click and type."
        }), "name" to name)

        /** Null for one this app can't read, or an older host's, which has none. */
        fun decode(value: JsonElement?): BrowserState? = runCatching { value?.let { WireJson.decodeFromJsonElement(serializer(), it) } }.getOrNull()
    }
}
