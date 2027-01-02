package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import com.codync.android.core.AccessGroup
import com.codync.android.core.listedRows
import com.codync.android.core.local
import com.codync.android.core.networkDefault
import com.codync.android.core.accessLevelName
import com.codync.android.core.NetworkComputer
import com.codync.android.core.NetworkInfo
import com.codync.android.core.NetworkRule
import com.codync.android.core.NetworkSession
import com.codync.android.core.NetworkView
import com.codync.android.core.SESSION_WAKES
import com.codync.android.core.fill
import com.codync.android.design.*
import com.kyant.shapes.Capsule

/** [NetworkPage] as a sheet, over a bot's details. */
@Composable internal fun NetworkSheet(view: NetworkView, store: AppStore) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Network))
    NetworkPage(view, store) { PageHeader("Network", icon = "codync.network") }
}

/**
 * One computer's networks, a page of the More tab, read-only (iOS `NetworkPage`): in each, the computers with the bots each offers
 * and who may message the bots here; the account's cloud assistant apps (renamed or forgotten here: a name, not access);
 * whether cloud assistants may reach its bots; and who else may reach it (cloud assistants, sessions, apps). Other changes
 * are made on a computer.
 */
@Composable internal fun NetworkPage(view: NetworkView?, store: AppStore, padding: PaddingValues = PaddingValues(Space.s20), header: @Composable () -> Unit = {}) {
    // Presence as of now: the host asks the others when stale, and its event updates this.
    LaunchedEffect(Unit) { store.refreshNetwork() }
    var showOlder by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        header()
        CardForm(padding = padding) {
            if (view?.shown != true) EmptyState("codync.network", "No network yet", Modifier.fillMaxWidth().padding(vertical = Space.s24),
                "Add this computer to a network to let its bots work on other computers.")
            if (view == null) return@CardForm
            // One section per network; who may message the bots here where it has rules or says its default.
            for (network in view.networks) {
                CardSection(network.name) {
                    for (computer in network.computers) row { NetworkComputerRow(computer) }
                }
                val fallback = view.accessRules.networkDefault(network.id)
                if (network.rules.isNotEmpty() || fallback != null) CardSection("Who may message bots here", network.rulesFooter(fallback != null, translator())) {
                    for (rule in network.rules) row { RuleRow(network, rule) }
                    fallback?.let { row { AccessRuleRow("${tr("Any computer")} → ${tr("any bot")}", accessLevelName(it.level), it.note(translator())) } }
                }
            }
            // The note that changes happen at a computer closes the networks, after the last one's rules.
            if (view.networks.isNotEmpty()) CardSection(footer = "Changes are made on a computer: in Codync's settings there, or with codync-host network.") {}
            if (view.sessions.isNotEmpty()) {
                // In the host's order: running first, then the most recent.
                val (older, recent) = view.sessions.partition { it.older }
                CardSection("Agents", "Bots and other agents message these sessions at their address; each reads its mail itself.") {
                    for (session in recent) row { NetworkSessionRow(session) }
                    if (older.isNotEmpty()) row {
                        Disclosure(showOlder, { showOlder = !showOlder }, Modifier.semantics { testTagsAsResourceId = true }.testTag("network.olderSessions"), {
                            Text(fill(tr("Older sessions: {count}"), "count" to older.size.toString()), style = Type.subheadline, color = Palette.secondary)
                        }) { for (session in older) NetworkSessionRow(session) }
                    }
                }
            }
            // The computer's limit on those sessions' wakes by push: computer-wide, since they belong to no bot.
            view.sessionWakes?.let { limit -> CardSection("Limits") { limitRow(SESSION_WAKES, limit) { store.setSessionWakes(it) } } }
            if (view.cloudAssistants.isNotEmpty()) CloudAssistantsCard(view.cloudAssistants, store)
            if (view.assistantsAvailable) CardSection(footer = "ChatGPT or Claude in your Codync account can message this computer's bots when it's on. Codync's cloud can read these calls.") {
                row { ValueRow("Cloud assistants", if (view.assistants) "On" else "Off") }
            }
            AccessRulesCards(view.accessRules)
        }
    }
}

/** A coding agent's session: whether it runs, its logo and title (else address), then its address, what it does and how it gets its mail. */
@Composable private fun NetworkSessionRow(session: NetworkSession) {
    val detail = listOfNotNull(session.title?.let { session.address }, session.stateTitle?.let { tr(it) }, session.tierTitle?.let { tr(it) })
        .joinToString(" · ")
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        // No state, no dot: unknown isn't offline.
        val dot = session.dotTitle?.let { tr(it) }
        Box(Modifier.padding(horizontal = Space.s2).size(8.dp).clip(Capsule())
            .then(if (session.state == null) Modifier else Modifier.background(if (session.runs) Palette.added else Palette.tertiary))
            .then(if (dot == null) Modifier else Modifier.semantics { contentDescription = dot }))
        AgentIcon(session.registry, 18.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(session.title ?: session.address, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (detail.isNotEmpty()) Text(detail, style = Type.footnote, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/**
 * The access rules for cloud assistants, sessions and apps in one card, the defaults last, then this computer's own row,
 * read-only (the table is changed on the computer); other computers' rows show in each network's own card above.
 */
@Composable private fun AccessRulesCards(groups: List<AccessGroup>) {
    val rows = groups.listedRows()
    val local = groups.local()
    if (rows.isEmpty() && local == null) return
    val translate = translator()
    CardSection("Who may do what here", "Change these on the computer.") {
        for (rule in rows) row {
            AccessRuleRow(rule.describe(translate), rule.levelName, rule.defaultNote(translate), marksApp = rule.goesToApp && rule.defaultLevel == null)
        }
        local?.let { row { AccessRuleRow(tr("Between your threads and bots"), accessLevelName(it.level), it.note(translate), it.detail?.let(translate)) } }
    }
}

/** One access rule, read-only: whom it is about and its [level] (untranslated). A default says so under its name; a rule
 * to an app says that too, beside a bot of the same name. */
@Composable private fun AccessRuleRow(text: String, level: String, note: String? = null, detail: String? = null, marksApp: Boolean = false) {
    val app = tr("App")
    WordsRow(words = {
        Text(buildAnnotatedString {
            append(text)
            if (marksApp) withStyle(Type.caption.toSpanStyle().copy(color = Palette.tertiary)) { append(" $app") }
        }, style = Type.body, color = Palette.text)
        note?.let { Text(it, style = Type.caption, color = Palette.secondary) }
        detail?.let { Text(it, style = Type.caption, color = Palette.tertiary) }
    }) { Text(tr(level), style = Type.body, color = Palette.secondary) }
}

/** One rule, read-only, and under it what it says of a part that names nobody now: rules are changed on the computer. */
@Composable private fun RuleRow(network: NetworkInfo, rule: NetworkRule) {
    Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
        Text(network.describe(rule, translator()), style = Type.body, color = Palette.text)
        rule.note(translator())?.let { Text(it, style = Type.caption, color = Palette.secondary) }
    }
}

/** One computer: its name and role, whether it answers, and the bots it offers. */
@Composable private fun NetworkComputerRow(computer: NetworkComputer) {
    val bots = computer.agents.joinToString(", ") { it.name }.ifEmpty { tr("No bots") }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.padding(horizontal = Space.s2).size(8.dp).clip(Capsule())
            .background(if (computer.me || computer.online) Palette.added else Palette.tertiary))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                Text(computer.name, Modifier.weight(1f, fill = false), style = Type.body.semibold, color = Palette.text,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(tr(computer.roleTitle), style = Type.caption, color = Palette.secondary)
            }
            Text("${tr(computer.presence)} · $bots", style = Type.footnote, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}
