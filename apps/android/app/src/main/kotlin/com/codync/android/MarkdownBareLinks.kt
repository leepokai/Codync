package com.codync.android

/**
 * Keeps a reply's bare web addresses whole before its inline Markdown is parsed (iOS
 * `MarkdownBareLinks.protect`): the autolink extension links addresses only after emphasis has run, so
 * `https://a.dev/_x_/y` or a `__init__.py` path would otherwise come apart into italic or bold pieces.
 */
internal object MarkdownBareLinks {
    /** An address as the source has it, ending before trailing punctuation and emphasis markers. */
    private val address = Regex("""(?<![A-Za-z0-9<])https?://[^\s<>`\\\[\]]*[^\s<>`\\\[\]_*.,:;!?'")]""", RegexOption.IGNORE_CASE)
    private val ticks = Regex("`+")

    /**
     * Escapes the emphasis markers inside [source]'s bare addresses. The markers around an address
     * stay (`**https://x.dev**` is bold), and code spans keep their text, as escapes don't apply there.
     */
    fun protect(source: String): String {
        if ('_' !in source && '*' !in source) return source
        val code = codeSpans(source)
        return address.replace(source) { match ->
            if (code.any { it.first <= match.range.last && match.range.first <= it.last }) match.value
            else match.value.replace("_", "\\_").replace("*", "\\*")
        }
    }

    /** The code spans in [source]: a backtick run up to the next run of the same length. */
    private fun codeSpans(source: String): List<IntRange> {
        val runs = ticks.findAll(source).map { it.range }.toList()
        return buildList {
            var index = 0
            while (index < runs.size) {
                val open = runs[index]
                val close = (index + 1 until runs.size).firstOrNull { runs[it].count() == open.count() }
                if (close != null) add(open.first..runs[close].last)
                index = (close ?: index) + 1
            }
        }
    }
}
