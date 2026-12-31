package com.codync.android.core

import kotlinx.serialization.Serializable

/** What `browserFrame` answers: the tab in front of one conversation, with a picture when it isn't the one asked from (iOS `BrowserFrame`). */
@Serializable data class BrowserFrame(val open: Boolean, val number: Long = 0, val control: String? = null, val url: String? = null,
    val dialog: Question? = null, val picture: Picture? = null, val instance: String? = null) {
    /** [jpeg] is base64; [width] and [height] are the page's own size, which [BrowserInput]'s places are parts of. */
    @Serializable data class Picture(val jpeg: String, val width: Double, val height: Double)

    /** A question the page put over itself, which its picture doesn't show; [kind] is `alert`, `confirm`, `prompt` or `beforeunload`. */
    @Serializable data class Question(val kind: String, val text: String)
}
