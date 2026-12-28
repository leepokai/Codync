package com.codync.android.core

/**
 * The sign-in link a setup terminal printed last, for its Copy link button (iOS `SignInLink`): a hyperlink's target
 * when the agent marks one (OSC 8), else the last http(s) address in the text, its lines joined when the agent broke a
 * long address over several (a narrow phone terminal). [output] is the terminal's raw output.
 */
object SignInLink {
    private val marked = Regex("\u001B\\]8;[^;\u0007\u001B]*;(https?://[^\u0007\u001B]+)(?:\u0007|\u001B\\\\)")
    private val osc = Regex("\u001B\\][^\u0007\u001B]*(?:\u0007|\u001B\\\\)")
    private val csi = Regex("\u001B\\[[0-?]*[ -/]*[@-~]")
    private val escape = Regex("\u001B.")
    private const val URL_CHARACTERS = "-._~:/?#[]@!$&'()*+,;=%"

    fun find(output: String): String? {
        marked.findAll(output).lastOrNull()?.let { return it.groupValues[1] }
        val lines = output.replace(osc, "").replace(csi, "").replace(escape, "").replace("\r\n", "\n").replace('\r', '\n').split('\n')
        val at = lines.indexOfLast { "http://" in it || "https://" in it }
        if (at < 0) return null
        val line = lines[at]
        val start = line.indexOf("https://").takeIf { it >= 0 } ?: line.indexOf("http://")
        val rest = line.substring(start).trimEnd(' ')
        val link = StringBuilder(rest.takeWhile(::urlCharacter))
        // ponytail: a following line made only of address characters continues it; one that happens to be (a bare
        // word) would be glued on too. Agents print the address alone, with a blank line or a prompt after it.
        if (link.length == rest.length) for (next in lines.drop(at + 1)) {
            val piece = next.trim(' ')
            if (piece.isEmpty() || !piece.all(::urlCharacter)) break
            link.append(piece)
            if (next.length < line.length) break
        }
        return link.toString().takeIf { it.length > "https://".length }
    }

    private fun urlCharacter(c: Char) = c.code < 128 && (c.isLetterOrDigit() || c in URL_CHARACTERS)
}
