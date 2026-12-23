package com.codync.android.core

/**
 * The draft of a settings form that saves as you edit (iOS `AutosavedDraft`), with what it is weighed against: the bot as
 * the form last saw it on the host ([known]) and the draft its save on the way carries ([sent]). Without [sent], the echo
 * of the form's own save reads as a change made elsewhere and takes back an edit undone meanwhile. Saves go one at a
 * time: [sending], then [landed].
 */
data class AutosavedDraft(val draft: BotDraft, private val known: BotDraft = draft, private val sent: BotDraft? = null) {
    /** The host has [fresh] now: each field not edited here takes it. */
    fun followed(fresh: BotDraft, onUndo: () -> Unit = {}): AutosavedDraft {
        val followed = draft.rebased(known, fresh, sent ?: known)
        if (sent != null && followed != draft.rebased(known, fresh)) onUndo()
        return copy(draft = followed, known = fresh)
    }

    /** This form with its draft on the way over [saved], the bot the host has now; null when that has every edit already. */
    fun sending(saved: BotDraft): AutosavedDraft? = followed(saved).takeIf { it.draft != saved }?.let { it.copy(sent = it.draft) }

    /** The save on the way ended: the host has [saved], or refused it (null). */
    fun landed(saved: BotDraft?, onUndo: () -> Unit = {}) = (if (saved == null) this else followed(saved, onUndo)).copy(sent = null)
}
