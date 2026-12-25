package com.codync.android.core

/**
 * The message box while on-device speech writes into it (iOS `DictatedText`): the user's own text, and between it the words
 * heard so far. Each time the words change they take the earlier ones' place, and what the user typed meanwhile stays;
 * without the words, the box is only what the user wrote. [head] is the user's text before the words (at first the draft
 * dictation starts after), [words] has the space before them, and [tail] was typed after them.
 */
data class DictatedText(private val head: String, private val words: String = "", private val tail: String = "") {
    /** The box. */
    val box get() = head + words + tail

    /** With [heard] in place of the words heard before, in the box as it is now. */
    fun heard(heard: String, box: String): DictatedText {
        val now = typed(box)
        val joined = DictationText.join(now.head, heard)
        // A blank draft goes as its first words come.
        val head = if (joined.startsWith(now.head)) now.head else ""
        return DictatedText(head, joined.substring(head.length), now.tail)
    }

    /** The box without the words: the draft from before, and what the user typed meanwhile. */
    fun discarded(box: String): String {
        val (head, _, tail) = typed(box)
        val spaced = tail.firstOrNull()?.isWhitespace() == true && head.lastOrNull()?.isWhitespace() == false
        return if (spaced) head + tail else DictationText.join(head, tail.trimStart())
    }

    /**
     * With what the user changed since the words last did: all around the words while those stand whole in the box, else one
     * stretch of it, replaced by another. Typed into the words, it goes after them, where the next words don't write over it.
     */
    private fun typed(now: String): DictatedText {
        val old = box
        if (old == now) return this
        wordsAt(now)?.let { return copy(head = now.take(it), tail = now.drop(it + words.length)) }
        var start = old.commonPrefixWith(now).length
        var same = old.drop(start).commonSuffixWith(now.drop(start)).length
        // Never half of an emoji's two characters.
        if (start < old.length && start < now.length && start > 0 && now[start - 1].isHighSurrogate()) start--
        if (same > 0 && old[old.length - same].isLowSurrogate()) same--
        val end = old.length - same
        val new = now.substring(start, now.length - same)
        val afterWords = head.length + words.length
        val isDraft = start < head.length || end <= head.length
        return copy(
            head = head.replaceRange(minOf(start, head.length), minOf(end, head.length), if (isDraft) new else ""),
            tail = tail.replaceRange(maxOf(start - afterWords, 0), maxOf(end - afterWords, 0), if (isDraft) "" else new),
        )
    }

    /**
     * Where the words stand whole in the box [now], or null. The user's own text may hold the same words: theirs is the place
     * with the most of it around, and at least half, or the box holds another text.
     */
    private fun wordsAt(now: String): Int? {
        if (words.isEmpty()) return null
        val own = { at: Int -> kept(head, now.take(at)) + kept(tail, now.drop(at + words.length)) }
        return generateSequence(now.indexOf(words)) { now.indexOf(words, it + 1) }.takeWhile { it >= 0 }
            .maxByOrNull(own)?.takeIf { own(it) * 2 >= head.length + tail.length }
    }

    /** How many characters of [a] still open or close [b]. */
    private fun kept(a: String, b: String): Int {
        val start = a.commonPrefixWith(b).length
        return start + a.drop(start).commonSuffixWith(b.drop(start)).length
    }
}
