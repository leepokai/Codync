package com.codync.android

import com.codync.android.core.CompactionTokens
import com.codync.android.core.Compaction
import com.codync.android.core.IdleAdvice
import com.codync.android.design.MenuItem

/** Compact while idle's time and size as the summarizing menu changes them: the user's own ([after] minutes, [size]
 *  tokens; null: the recommended ones), what the host says of them ([advice]), and what saves one. */
internal class IdleControl(val advice: IdleAdvice, val after: Int?, val size: Long?, val setAfter: (Int?) -> Unit, val setSize: (Long?) -> Unit) {
    /**
     * The two rows below Compact while idle while it is on: how long the chat is idle first, and from what size on. Each
     * shows its value under its name and opens the recommended one with the reason, the listed ones (what one costs is said
     * before it's picked) and one the user types ([ask]). [sizes]: what the bot's window holds, null until its agent has told
     * it; [tr]: the app's language.
     */
    fun rows(sizes: CompactionTokens?, tr: (String) -> String, ask: (Asked) -> Unit): List<MenuItem> = listOf(
        MenuItem("Idle time", detail = advice.timeText(after, tr), children = times(tr) { ask(Asked.IdleTime) }),
        MenuItem("Chat size", detail = advice.sizeText(size, tr), children = sizes(sizes, tr) { ask(Asked.IdleSize) }))

    /** Each run of times that cost the same starts after a divider, under a line saying what they cost. */
    private fun times(tr: (String) -> String, custom: () -> Unit): List<MenuItem> {
        val presets = advice.minutes.presets
        val recommended = MenuItem(advice.timeText(null, tr), selected = after == null, verbatim = true, detail = advice.time.reason) { setAfter(null) }
        val listed = presets.flatMapIndexed { index, minutes ->
            val cost = advice.costOf(minutes)
            val starts = index == 0 || cost != advice.costOf(presets[index - 1])
            val line = cost?.takeIf { starts }?.let { MenuItem(it, divider = true, enabled = false) }
            listOfNotNull(line, MenuItem(IdleAdvice.minutesLabel(minutes, tr), selected = after == minutes, divider = starts && line == null, verbatim = true) { setAfter(minutes) })
        }
        return listOf(recommended) + listed + MenuItem("Custom time…", selected = after != null && after !in presets, divider = true, action = custom)
    }

    private fun sizes(sizes: CompactionTokens?, tr: (String) -> String, custom: () -> Unit): List<MenuItem> {
        val recommended = MenuItem(advice.sizeText(null, tr), selected = size == null, verbatim = true, detail = advice.size.reason) { setSize(null) }
        if (sizes == null) return listOf(recommended, MenuItem("Sizes show after the bot's next reply", divider = true, enabled = false))
        val listed = sizes.presets.mapIndexed { index, tokens ->
            MenuItem(Compaction.sizeLabel(tokens), selected = size == tokens, divider = index == 0, verbatim = true, detail = advice.costOf(tokens)) { setSize(tokens) }
        }
        return listOf(recommended) + listed + MenuItem("Custom size…", selected = size != null && size !in sizes.presets, divider = true, action = custom)
    }
}

/** A value the summarizing menu has the user type: the size the chat is summarized at, or Compact while idle's time or size. */
internal enum class Asked { Size, IdleTime, IdleSize }
