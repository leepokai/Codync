package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.FallbackPhrase
import com.codync.android.core.FallbackShort
import com.codync.android.core.Login
import com.codync.android.core.Resting
import com.codync.android.core.WorkTask
import com.codync.android.core.fallbackNames
import com.codync.android.core.fallbackShort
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
    val agent = backendNamer(state)
    return { login, own ->
        val backend = agentBackends(state).firstOrNull { it.id == login.backend }
        val loginProfile = login.loginProfile?.let { id -> backend?.loginProfiles?.firstOrNull { it.id == id }?.name ?: unnamed }
            ?: if (own) backend?.defaultLoginProfile?.name ?: default else null
        agent(login.backend) + if (loginProfile != null) " ($loginProfile)" else ""
    }
}

/** The login a fallback stands in for, as the status row draws it: its agent's icon with its login profile's initials
 *  ([badge]), dimmed until it's [back]. */
internal class StatusHead(val backend: String, val badge: String?, val back: Boolean)

/** The initials a login profile's badge shows ("Work Account" → "WA"). */
internal fun loginInitials(name: String): String =
    name.split(Regex("[\\s@._-]+")).filter { it.isNotEmpty() }.take(2).joinToString("") { it.take(1) }.uppercase()

/** [login]'s status head: its profile's initials where it runs on one. */
internal fun statusHead(state: AppState, login: Login, back: Boolean): StatusHead {
    val profile = login.loginProfile?.let { id -> agentBackends(state).firstOrNull { it.id == login.backend }?.loginProfiles?.firstOrNull { it.id == id } }
    return StatusHead(login.backend, profile?.name?.let(::loginInitials)?.takeIf { it.isNotEmpty() }, back)
}

/**
 * The first row of a model menu on a fallback or a thread's own pick (iOS `RunStatusRow`), one line: the login it stands in
 * for ([head]; its whole sentence, [line], is what it says to accessibility), [text] in short ("Usage limit") with its
 * quieter end ([detail]: "Resets 3:00 PM"), which gives way first, then its [actions] (Switch back, Follow the bot); [busy]
 * while one is under way. Buttons that don't fit beside a few words of the text go under it, wrapping, never cut off.
 */
@Composable internal fun ModelStatusRow(state: AppState, line: String, text: String, detail: String?, head: StatusHead?, actions: List<StatusAction>,
    busy: Boolean) {
    val tertiary = Palette.tertiary
    Layout({
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            head?.let { StatusHeadIcon(state, it, line) }
            Text(buildAnnotatedString {
                append(text)
                detail?.let { withStyle(SpanStyle(color = tertiary)) { append(" · $it") } }
            }, style = Type.footnote, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s8), verticalArrangement = Arrangement.spacedBy(Space.s6)) {
            if (busy) Spinner()
            else for (action in actions) CompactSecondaryButton(action.title, action.run)
        }
    }, Modifier.padding(start = Space.s12, end = Space.s12, top = Space.s12).fillMaxWidth().heightIn(min = 44.dp).clip(RoundedRectangle(Radius.xl))
        .background(Palette.surface).padding(start = Space.s14, end = Space.s6, top = Space.s4, bottom = Space.s4)) { (summary, buttons), constraints ->
        val width = constraints.maxWidth
        val gap = Space.s8.roundToPx()
        val oneLine = buttons.maxIntrinsicWidth(constraints.maxHeight)
        if (oneLine == 0 || oneLine + gap + 140.dp.roundToPx() <= width) {
            val shownButtons = buttons.measure(Constraints(maxWidth = oneLine))
            val shown = summary.measure(Constraints(maxWidth = (width - oneLine - if (oneLine > 0) gap else 0).coerceAtLeast(0)))
            val height = maxOf(shown.height, shownButtons.height, constraints.minHeight)
            layout(width, height) {
                shown.place(0, (height - shown.height) / 2)
                shownButtons.place(width - shownButtons.width, (height - shownButtons.height) / 2)
            }
        } else {
            val pad = 4.dp.roundToPx()
            val shown = summary.measure(Constraints(maxWidth = width))
            val shownButtons = buttons.measure(Constraints(maxWidth = width))
            val height = pad + shown.height + 6.dp.roundToPx() + shownButtons.height + pad
            layout(width, height) {
                shown.place(0, pad)
                shownButtons.place(0, height - pad - shownButtons.height)
            }
        }
    }
}

/** A login's icon in the status row, as the agent's own with its profile's initials on a badge at the corner. */
@Composable private fun StatusHeadIcon(state: AppState, head: StatusHead, line: String) {
    Box(Modifier.size(width = 26.dp, height = 22.dp).alpha(if (head.back) 1f else 0.45f).semantics { contentDescription = line },
        contentAlignment = Alignment.CenterStart) {
        AgentIcon(agentRegistry(state, head.backend), 18.dp)
        head.badge?.let {
            Text(it, Modifier.align(Alignment.BottomEnd).clip(RoundedRectangle(Radius.xs)).background(Palette.text).padding(horizontal = Space.s2),
                style = Type.mini.bold, color = Palette.background, maxLines = 1, softWrap = false)
        }
    }
}

/** A bot chat's status row while it runs on a fallback: why its own login can't answer, or that it is back, and Switch back to it. */
@Composable internal fun ChatFallbackStatus(bot: Bot, state: AppState, store: AppStore, close: () -> Unit) {
    val step = bot.agentStep ?: return
    val (to, own) = fallbackNames(step.login, step.model, bot.login, bot.model, tr("Default"), loginNamer(state))
    val rest = bot.headRest()
    FallbackStatusRow(state, fallbackStatusPhrase(to, own, rest, step.headBack, RelativeTime::clock),
        fallbackShort(step.login, bot.login, bot.model, rest, step.headBack, tr("Default"), RelativeTime::clock), statusHead(state, bot.login, step.headBack),
        listOf(StatusAction(tr("Switch back")) { close(); store.switchBack(bot.id) }), busy = switchBackKey(bot.id) in state.busy)
}

/** The status row of a fallback: its sentence ([phrase]) for accessibility, its [short] words on the row. */
@Composable private fun FallbackStatusRow(state: AppState, phrase: FallbackPhrase, short: FallbackShort, head: StatusHead, actions: List<StatusAction>,
    busy: Boolean) {
    val text = listOfNotNull(short.model, tr(short.reason)).joinToString(" · ")
    ModelStatusRow(state, fill(tr(phrase.key), phrase.values), text, short.detail?.let { fill(tr(it.key), it.values) }, head, actions, busy)
}

/**
 * A thread's status row (iOS `ThreadModelChip`'s): on a fallback why the login it fell back from can't answer, and Switch
 * back to it; on a pick of its own ([WorkTask.pinned], where the computer can drop it), that it's picked for the thread and
 * Follow the bot; on permissions, Fast mode or summarizing of its own (its permissions' `own`, where the computer can drop
 * them), that they're picked for it and Use the bot's settings.
 */
@Composable internal fun ThreadFallbackStatus(botId: String, task: WorkTask, state: AppState, store: AppStore, close: () -> Unit) {
    val taskId = task.id
    val fallback = task.fallback
    val follows = task.pinned && state.followsBot
    val ownSettings = task.permissions?.own == true && state.threadOptions
    if (fallback == null && !follows && !ownSettings) return
    val actions = listOfNotNull(
        fallback?.let { StatusAction(tr("Switch back")) { close(); store.switchBack(botId, taskId) } },
        StatusAction(tr("Follow the bot")) { close(); store.followBot(botId, taskId) }.takeIf { follows },
        StatusAction(tr("Use the bot's settings")) { close(); store.useBotSettings(botId, taskId) }.takeIf { ownSettings },
    )
    val busy = switchBackKey(botId, taskId) in state.busy || threadModelKey(botId, taskId) in state.busy ||
        threadOptionKey(botId, taskId, "follow") in state.busy
    if (fallback == null) {
        val text = tr(if (follows) "Picked for this thread" else "Settings picked for this thread")
        ModelStatusRow(state, text, text, null, null, actions, busy)
        return
    }
    val (to, own) = fallbackNames(fallback.login, fallback.model, fallback.head.login, fallback.head.model, tr("Default"), loginNamer(state))
    FallbackStatusRow(state, fallbackStatusPhrase(to, own, fallback.rest, fallback.headBack, RelativeTime::clock),
        fallbackShort(fallback.login, fallback.head.login, fallback.head.model, fallback.rest, fallback.headBack, tr("Default"), RelativeTime::clock),
        statusHead(state, fallback.head.login, fallback.headBack), actions, busy)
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
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s2)) {
        Symbol("arrow.turn.down.right", size = 11.dp, tint = Palette.secondary, contentDescription = tr("On a fallback"))
        if (back) {
            val recovered = tr("Recovered")
            Box(Modifier.size(6.dp).clip(Capsule()).background(Palette.added).semantics { contentDescription = recovered })
        }
    }
}
