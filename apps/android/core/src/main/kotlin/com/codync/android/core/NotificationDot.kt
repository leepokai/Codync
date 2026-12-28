package com.codync.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/**
 * The one mark every list shows for what is new (docs/design/notification-dots.md, iOS `NotificationDot`), the host's
 * `dot`: never a count, and only one at a time, amber over red over white. Declared lowest first, so the highest of
 * several is their `maxOrNull()`.
 */
@Serializable
enum class NotificationDot(val wire: String, val label: String) {
    /** A new reply, or a thread the user started finished, not yet seen: it goes once opened. */
    @SerialName("unread") Unread("unread", "Unread"),
    /** A thread the user started failed or was stopped, and they haven't looked since: it goes once opened. */
    @SerialName("failed") Failed("failed", "Failed"),
    /** A card (a permission, a question, a sign-in) waits on the user: it goes only once answered. */
    @SerialName("needsYou") NeedsYou("needsYou", "Needs you");

    /** It goes once the user opens what it is on (white and red); amber waits for an answer. */
    val clearsOnOpen: Boolean get() = this != NeedsYou

    /** What UI tests find it by (`dot-unread`). */
    val accessibilityId: String get() = "dot-$wire"

    companion object {
        /** The dot a wire name stands for; null for none, or one this app doesn't know (a newer host's). */
        fun of(wire: String?): NotificationDot? = entries.firstOrNull { it.wire == wire }

        /** A bot's chat from a host before dots, as the host works it out: amber while a card waits, else white while
         *  a message is unread. */
        fun ofChat(unread: Int, waiting: Int): NotificationDot? = when {
            waiting > 0 -> NeedsYou
            unread > waiting -> Unread
            else -> null
        }
    }
}

/** The dot that shows for several things (a tab, a folded heading): the highest of theirs, null when all is seen. */
fun <T> Iterable<T>.highestDot(dot: (T) -> NotificationDot?): NotificationDot? = mapNotNull(dot).maxOrNull()
