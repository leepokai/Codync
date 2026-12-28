package com.codync.android

import android.content.Context

// The artifact viewer's page between its blurred header and the message box over its end: what the page needs for it is
// `artifact-page.js` in the iPhone's Kit, the one script all three apps run in it (docs/features/artifacts/page-script.md).

/** That script, among the app's assets (`app/build.gradle.kts`). */
internal fun pageScript(context: Context): String = context.assets.open("artifact-page.js").bufferedReader().use { it.readText() }

/** What the viewer posts to its page while the message box over it opens, closes or grows. */
internal fun bottomInsetMessage(bottom: Int) = "codync-bottom:$bottom"

/**
 * Where the page script goes: after the page's doctype and the byte order mark, comments and space before it, since markup
 * before the doctype would drop the page into quirks mode; at the start without one.
 */
private fun afterDoctype(html: String): Int {
    var at = if (html.startsWith('\uFEFF')) 1 else 0
    while (true) {
        while (at < html.length && html[at].isWhitespace()) at += 1
        if (!html.startsWith("<!--", at)) break
        val end = html.indexOf("-->", at + 4)
        if (end < 0) return 0
        at = end + 3
    }
    if (!html.regionMatches(at, "<!doctype", 0, 9, ignoreCase = true)) return 0
    val end = html.indexOf('>', at)
    return if (end < 0) 0 else end + 1
}

/**
 * The viewer's copy of an artifact's HTML, with the page [script] after its doctype; what is shared stays as it was. [top]
 * and [bottom]: how much of its ends the viewer covers as it loads, in dp (CSS pixels).
 */
internal fun viewerPage(html: String, script: String, top: Int, bottom: Int): String {
    val at = afterDoctype(html)
    return html.substring(0, at) + "<script>($script)($top, $bottom)</script>" + html.substring(at)
}
