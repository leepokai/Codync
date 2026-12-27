package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.Fallback
import com.codync.android.core.Login
import com.codync.android.core.LoginSeat
import com.codync.android.core.ThreadSetup
import com.codync.android.core.fill
import com.codync.android.core.restOf
import com.codync.android.design.*
import com.kyant.shapes.Capsule

/** What an [AgentRow] says of the agent it stands for (iOS `AgentStepShown`). */
internal data class AgentStepShown(
    val login: Login,
    val seat: LoginSeat,
    /** The model and its effort ("Opus 5.6 · High"), or a custom agent's command. */
    val running: String,
    val fast: Boolean = false,
    /** Its login can't answer now, whatever the model. */
    val resting: Boolean = false,
    /** Why or until when, in a word or two ("Resets 4:10 PM", "Signed out"), and the whole line for TalkBack. */
    val rest: String? = null,
    val restLine: String? = null,
)

/** [step] as its row shows it: [bot] is the saved one, for its resting agents. It has the computer give the login's model
 *  list, which names its model and tells + which are left. */
@Composable internal fun agentStepShown(state: AppState, store: AppStore, step: Fallback, bot: Bot?, fast: Boolean = false, command: String? = null): AgentStepShown {
    val seat = if (step.backend == "custom") customSeat() else seatOf(state, step.login)
    val model = modelChipName(state, store, step.login, ThreadSetup.Model.of(step.model, step.modelOptions)) ?: tr("Default")
    val rest = bot?.restOf(step.login)
    val shown = rest ?: bot?.restOf(step.login, step.model)
    return AgentStepShown(step.login, seat, command?.takeIf { step.backend == "custom" && it.isNotEmpty() } ?: model, fast, rest != null,
        shown?.shortLine(appFormat().clock(shown.until))?.let { fill(tr(it.key), it.values) }, shown?.let { tr(it.line(appFormat().clock(it.until))) })
}

/**
 * An agent in a settings card (the bot's own, a fallback, the threads', dreaming's; iOS `AgentRow`), as the desktop's row:
 * its logo, dimmed while its login can't answer, and its name, with the login, the model and its effort on a quieter line
 * under it, how it stands at the right ("In use", "Resets 4:10 PM") and a chevron. A tap opens its model panel ([open]).
 * [inUse]: the chat runs on it while the bot's own agent can't answer. [actions]: what TalkBack can do with it besides.
 */
@Composable internal fun AgentRow(state: AppState, agent: AgentStepShown, inUse: Boolean = false, actions: List<CustomAccessibilityAction> = emptyList(),
    open: () -> Unit) {
    val summary = (listOf(agent.seat.name, agent.running) + listOfNotNull(tr("Fast").takeIf { agent.fast })).joinToString(" · ")
    val standing = if (inUse) tr("In use") else agent.restLine
    val focus = LocalFocusManager.current
    // The form's keyboard goes, as iOS puts it away under a sheet: it would cover half the panel.
    Row(Modifier.fillMaxWidth().plainButton { focus.clearFocus(); open() }.clearAndSetSemantics {
        contentDescription = summary
        if (standing != null) stateDescription = standing
        if (actions.isNotEmpty()) customActions = actions
    }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Row(Modifier.alpha(if (agent.resting) 0.4f else 1f)) { AgentIcon(agentRegistry(state, agent.login.backend), 24.dp) }
        AgentWords(agent, inUse, Modifier.weight(1f))
        Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
    }
}

/** The row's words: two lines where they fit (a login's own name gives way, to 96dp, more with larger text); at larger text
 *  sizes, or with a long model name, one under another. */
@Composable private fun AgentWords(agent: AgentStepShown, inUse: Boolean, modifier: Modifier) {
    val account = agent.seat.account
    // What the app calls a login nobody named is never cut.
    val named = account != tr("Default login profile") && account != tr("New login profile")
    Layout(listOf<@Composable () -> Unit>(
        { Text(agent.seat.agent, style = Type.body, color = Palette.text) },
        {
            if (account != null) Text(account, style = Type.footnote, color = Palette.secondary, maxLines = if (named) 1 else Int.MAX_VALUE,
                overflow = if (named) TextOverflow.MiddleEllipsis else TextOverflow.Ellipsis)
        },
        { if (account != null) Text(" · ", style = Type.footnote, color = Palette.secondary) },
        {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
                Text(agent.running, Modifier.weight(1f, fill = false), style = Type.footnote, color = Palette.secondary)
                if (agent.fast) Symbol("bolt", size = 11.dp, tint = Palette.secondary)
            }
        },
        {
            if (inUse) Text(tr("In use"), Modifier.clip(Capsule()).background(Palette.bubbleUser).padding(horizontal = Space.s8, vertical = Space.s2),
                style = Type.caption.medium, color = Palette.text)
            else if (agent.rest != null) Text(agent.rest, style = Type.caption, color = Palette.tertiary)
        },
    ), modifier) { slots, constraints ->
        val (name, login, dot, running, standing) = slots.map { it.firstOrNull() }
        val width = constraints.maxWidth
        fun whole(part: Measurable?) = part?.maxIntrinsicWidth(Constraints.Infinity) ?: 0
        val gap = Space.s8.roundToPx()
        val between = Space.s2.roundToPx()
        val rest = whole(dot) + whole(running)
        // It grows with the text: a name cut to a few letters says less than one on a line of its own.
        val least = if (named) (96.dp * fontScale).roundToPx() else whole(login)
        val fits = whole(name) + (if (standing != null) gap + whole(standing) else 0) <= width &&
            minOf(whole(login), least) + rest <= width
        if (fits) {
            val loose = Constraints(maxWidth = width)
            val shownName = name?.measure(loose)
            val shownStanding = standing?.measure(loose)
            val shownRunning = running?.measure(loose)
            val shownDot = dot?.measure(loose)
            val shownLogin = login?.measure(Constraints(maxWidth = width - rest))
            val first = maxOf(shownName?.height ?: 0, shownStanding?.height ?: 0)
            val second = shownRunning?.height ?: 0
            layout(width, first + between + second) {
                shownName?.placeRelative(0, (first - shownName.height) / 2)
                shownStanding?.placeRelative(width - shownStanding.width, (first - shownStanding.height) / 2)
                var x = 0
                for (part in listOfNotNull(shownLogin, shownDot, shownRunning)) {
                    part.placeRelative(x, first + between + (second - part.height) / 2)
                    x += part.width
                }
            }
        } else {
            val shown = listOfNotNull(name, login, running, standing).map { it.measure(Constraints(maxWidth = width)) }
            layout(width, shown.sumOf { it.height } + between * (shown.size - 1)) {
                var y = 0
                for (part in shown) { part.placeRelative(0, y); y += part.height + between }
            }
        }
    }
}
