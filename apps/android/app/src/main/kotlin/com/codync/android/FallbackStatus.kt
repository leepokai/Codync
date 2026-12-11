package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.HeadRest
import com.codync.android.core.Login
import com.codync.android.core.Resting
import com.codync.android.core.WorkTask
import com.codync.android.core.fallbackNames
import com.codync.android.core.fallbackStatusPhrase
import com.codync.android.core.headRest
import com.codync.android.core.fill
import com.codync.android.core.login
import com.codync.android.core.modelFamilyName
import com.codync.android.core.restOf
import com.codync.android.core.seatRest
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle

// What the model menus say on a fallback (iOS `FallbackStatus`): the first row of the bot chat's and a thread's, the ↪ and
// recovered dot on their chips, and when a resting login of their agent row resets.

/** One way out of a fallback or a thread's own pick: its button's words, in the app's language, and what it does. */
internal class StatusAction(val title: String, val run: () -> Unit)

/**
 * "Claude Code (Work)": a login as the fallback lines name it, its login profile's name in brackets, the computer's own by
 * its name too when [own] asks for it (two logins of one agent told apart).
 */
@Composable internal fun loginNamer(state: AppState): (Login, own: Boolean) -> String {
    val unnamed = tr("New login profile")
    val default = tr("Default login profile")
    return { login, own ->
        val backend = agentBackends(state).firstOrNull { it.id == login.backend }
        val loginProfile = login.loginProfile?.let { id -> backend?.loginProfiles?.firstOrNull { it.id == id }?.name ?: unnamed }
            ?: if (own) backend?.defaultLoginProfile?.name ?: default else null
        backendName(state, login.backend) + if (loginProfile != null) " ($loginProfile)" else ""
    }
}

/**
 * The first row of a model menu on a fallback or a thread's own pick (iOS `FallbackStatusRow`): [text] says what runs and
 * why, then its [actions] (Switch back, Follow the bot); [busy] while one is under way.
 */
@Composable internal fun ModelStatusRow(text: String?, actions: List<StatusAction>, busy: Boolean) {
    Column(Modifier.padding(start = 12.dp, end = 12.dp, top = 12.dp).fillMaxWidth().clip(RoundedRectangle(20.dp)).background(Palette.surface)
        .padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        text?.let { Text(it, style = Type.subheadline, color = Palette.text) }
        if (busy) Spinner()
        else if (actions.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (action in actions) SecondaryButton(action.run) { Text(action.title, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        }
    }
}

/** A bot chat's status row while it runs on a fallback: which one and why, or that its own is back, and Switch back to it. */
@Composable internal fun ChatFallbackStatus(bot: Bot, state: AppState, store: AppStore, close: () -> Unit) {
    val step = bot.agentStep ?: return
    val (to, own) = fallbackNames(step.login, step.model, bot.login, bot.model, tr("Default"), loginNamer(state))
    val phrase = fallbackStatusPhrase(to, own, bot.headRest(), step.headBack, RelativeTime::clock)
    ModelStatusRow(fill(tr(phrase.key), phrase.values),
        listOf(StatusAction(fill(tr("Switch back to {agent}"), "agent" to own)) { close(); store.switchBack(bot.id) }),
        busy = switchBackKey(bot.id) in state.busy)
}

/**
 * A thread's status row (iOS `ThreadModelChip`'s): on a fallback which one and why, and Switch back to the login it fell
 * back from; on a pick of its own ([WorkTask.pinned], where the computer can drop it), that it's picked for the thread and
 * Follow the bot; on permissions, Fast mode or summarizing of its own (its permissions' `own`, where the computer can drop
 * them), that they're picked for it and Use the bot's settings.
 */
@Composable internal fun ThreadFallbackStatus(botId: String, task: WorkTask, state: AppState, store: AppStore, close: () -> Unit) {
    val taskId = task.id
    val fallback = task.fallback
    val follows = task.pinned && state.followsBot
    val ownSettings = task.permissions?.own == true && state.threadOptions
    if (fallback == null && !follows && !ownSettings) return
    val names = fallback?.let { fallbackNames(it.login, it.model, it.head.login, it.head.model, tr("Default"), loginNamer(state)) }
    val text = fallback?.let {
        val phrase = fallbackStatusPhrase(names!!.first, names.second, it.rest, it.headBack, RelativeTime::clock)
        fill(tr(phrase.key), phrase.values)
    } ?: tr(if (follows) "Picked for this thread" else "Settings picked for this thread")
    val actions = listOfNotNull(
        fallback?.let { StatusAction(fill(tr("Switch back to {agent}"), "agent" to names!!.second)) {
            close(); store.switchBack(botId, taskId)
        } },
        StatusAction(tr("Follow the bot")) { close(); store.followBot(botId, taskId) }.takeIf { follows },
        StatusAction(tr("Use the bot's settings")) { close(); store.useBotSettings(botId, taskId) }.takeIf { ownSettings },
    )
    ModelStatusRow(text, actions, busy = switchBackKey(botId, taskId) in state.busy || threadModelKey(botId, taskId) in state.busy ||
        threadOptionKey(botId, taskId, "follow") in state.busy)
}

/** What the agent row of a model menu says beside a login of [bot]'s chain that rests: "Resets 3:00 PM", "Fable · Resets 3:00 PM". */
@Composable internal fun seatNotes(bot: Bot?): (Login) -> String? {
    val translate = translator()
    return { login ->
        bot?.seatRest(login)?.let { rest: Resting ->
            val line = rest.seatLine(RelativeTime.clock(rest.until)).let { fill(translate(it.key), it.values) }
            rest.model?.let { modelFamilyName(it) + " · " + line } ?: line
        }
    }
}

/** The ↪ a chip or a thread's row shows while it runs on a fallback, with a small dot once the login it left is back. */
@Composable internal fun FallbackMark(back: Boolean) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        Symbol("arrow.turn.down.right", size = 11.dp, tint = Palette.secondary, contentDescription = tr("On a fallback"))
        if (back) {
            val recovered = tr("Recovered")
            Box(Modifier.size(6.dp).clip(Capsule()).background(Palette.added).semantics { contentDescription = recovered })
        }
    }
}
