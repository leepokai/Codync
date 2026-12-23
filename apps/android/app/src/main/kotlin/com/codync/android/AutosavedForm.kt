package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import com.codync.android.core.AutosavedDraft
import com.codync.android.core.Bot
import com.codync.android.core.BotDraft
import com.codync.android.core.LinkState
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

private fun recordUndo() { Analytics.capture(AnalyticsEvent.SettingsUndoPreserved) }

/** A settings form that saves as you edit: its draft, and what that is weighed against ([AutosavedDraft]). */
internal class AutosavedForm(saved: BotDraft) {
    var form by mutableStateOf(AutosavedDraft(saved))
    var draft: BotDraft
        get() = form.draft
        set(value) { form = form.copy(draft = value) }
}

/**
 * [bot]'s settings form, saved a moment after each change, like the desktop inspector: a change made elsewhere (a bot that
 * manages the team, another device) replaces each field not edited here. [done] gets each save's error, or null once it took.
 */
@Composable internal fun rememberAutosavedForm(bot: Bot, state: AppState, store: AppStore, done: (String?) -> Unit): AutosavedForm {
    val saved = BotDraft.from(bot)
    val form = remember(bot.id) { AutosavedForm(saved) }
    val online = state.actualConnection is LinkState.Ready
    val answer by rememberUpdatedState(done)
    LaunchedEffect(saved) { form.form = form.form.followed(saved, ::recordUndo) }
    LaunchedEffect(form.draft, online) {
        if (!online) return@LaunchedEffect
        delay(600)
        store.autosave(form) { answer(it) }
    }
    return form
}

/** Saves [form]'s edits once the bot's last save has ended (one at a time), also after the form closed meanwhile. */
private fun AppStore.autosave(form: AutosavedForm, done: (String?) -> Unit) = contextScope.launch {
    val id = form.draft.id ?: return@launch
    val saved = { state.value.bots.firstOrNull { it.id == id }?.let { BotDraft.from(it) } }
    do {
        state.first { !it.loading && settingsKey(id) !in it.busy }
        val next = saved()?.takeIf { form.draft.isValid }?.let { form.form.sending(it) } ?: return@launch
        form.form = next
        val started = saveSettings(next.draft) { error ->
            form.form = form.form.landed(if (error == null) saved() else null, ::recordUndo)
            done(error)
        }
        // Another form's save took the turn: wait for it too.
        if (!started) form.form = form.form.landed(null)
    } while (!started)
}
