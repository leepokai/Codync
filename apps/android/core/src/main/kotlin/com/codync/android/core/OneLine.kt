package com.codync.android.core

/** One line of text in a field that wraps, as a group's name is: a line break never stays in it (iOS `OneLine`). */
object OneLine {
    private val breaks = Regex("[\\n\\r\\u000B\\u000C\\u0085\\u2028\\u2029]+")

    /** [text] with each run of line breaks as one space, and none at its ends. */
    fun text(text: String): String = text.split(breaks).filter(String::isNotEmpty).joinToString(" ")

    /** What an edit leaves in the field; null for a Return typed into it, which changes nothing and ends the typing. */
    fun edited(old: String, new: String): String? = if (new != old && new.replace(breaks, "") == old) null else text(new)
}
