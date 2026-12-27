package com.codync.android

import androidx.compose.runtime.Composable
import com.codync.android.core.Pairing
import com.codync.android.core.fill
import com.codync.android.design.DialogAction
import com.codync.android.design.NoticeDialog
import com.codync.android.design.lastOf
import com.codync.android.design.tr
import java.net.URI

/** A pairing link opened from outside the app, and what it says. */
data class PairingLink(val link: String, val pairing: Pairing) {
    /** Where the link points, for a person to recognize: its first direct hosts, then the relay (iOS `Pairing.places`). */
    val places: String get() {
        val hosts = pairing.computer.urls.mapNotNull { runCatching { URI(it).host }.getOrNull() }.distinct()
        val more = if (hosts.size > SHOWN_HOSTS) listOf("…") else emptyList()
        val relay = pairing.computer.cloud?.let { relayHost(it) ?: "Cloudflare" }
        return (hosts.take(SHOWN_HOSTS) + more + listOfNotNull(relay)).joinToString(", ")
    }

    /** The name the link gives, as one short line: it comes from outside, so it can't push the question's own words away
     *  (iOS `Pairing.shownName`). */
    val shownName: String get() {
        val line = pairing.computer.name.replace(HIDDEN, " ").trim()
        return when {
            line.isEmpty() -> pairing.computer.id
            line.length > NAME_LENGTH -> line.take(NAME_LENGTH).trimEnd { it.isHighSurrogate() } + "…"
            else -> line
        }
    }

    private companion object {
        const val SHOWN_HOSTS = 3
        const val NAME_LENGTH = 40
        /** Control, formatting (text direction too) and line-breaking characters, and runs of spaces. */
        val HIDDEN = Regex("[\\p{Cc}\\p{Cf}\\p{Zl}\\p{Zp}\\s]+")
    }
}

/** With [link]'s question on screen: one at a time, so a second link never changes the one being answered. */
internal fun AccountContext.asking(link: PairingLink): AccountContext = if (pairingLink == null) copy(pairingLink = link) else this

/** Asks before a link opened from outside the app pairs this phone (iOS `RootView`). */
@Composable internal fun PairingLinkDialog(link: PairingLink?, answer: (PairingLinkAnswer) -> Unit) {
    val shown = lastOf(link) ?: return
    NoticeDialog(fill(tr("Pair with {name}?"), "name" to shown.shownName), link != null, {},
        fill(tr(PAIRING_LINK_MESSAGE), "address" to shown.places), onCancel = { answer(PairingLinkAnswer.Cancel) }) {
        listOf(DialogAction("Pair") { answer(PairingLinkAnswer.Pair) })
    }
}

private const val PAIRING_LINK_MESSAGE =
    "A link or code opened outside this app asks to pair this phone with that computer ({address}). Pair only if it comes from your own computer."
