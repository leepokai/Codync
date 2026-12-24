package com.codync.android

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.CloudComputer
import com.codync.android.core.Computer
import com.codync.android.core.ConnectionRoute
import com.codync.android.core.LinkState
import com.codync.android.core.ScreenCapability
import com.codync.android.core.ScreenState
import com.codync.android.core.CapabilityLine
import com.codync.android.core.capabilityLine
import com.codync.android.core.fill
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle

/**
 * Computer management: every computer this phone can use or ask for (paired here and in the account,
 * merged by computer ID), and the way to pair another (iOS `ComputersView`).
 */
@Composable internal fun ComputersView(app: AccountContext, states: List<AppState>, accounts: AccountStore, pair: () -> Unit, ask: (CloudComputer) -> Unit,
    extensions: (String) -> Unit, workflows: (String) -> Unit) {
    val signedIn = app.account.userId != null
    var confirmForget by remember { mutableStateOf<AppState?>(null) }
    var confirmRevoke by remember { mutableStateOf<CloudComputer?>(null) }
    var coloring by remember { mutableStateOf<String?>(null) }
    var naming by remember { mutableStateOf<Naming?>(null) }
    var voice by remember { mutableStateOf<String?>(null) }
    var network by remember { mutableStateOf<String?>(null) }
    var mcp by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(app.contextId) { accounts.refreshCloud() }
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        PageHeader("Computer management", icon = "gearshape")
        // One card per computer, so each one's rows read as its own.
        PullToRefresh(accounts::refreshComputers, Modifier.weight(1f)) { CardForm {
            for (state in states) {
                val id = state.computer.id
                val store = accounts.store(id) ?: continue
                val inAccount = app.cloudComputers.firstOrNull { it.computerId == id }
                CardSection {
                    computerRows(state, store, inAccount != null, app.isStale(state, states), app.access[id]?.code, app.account.userId != null,
                        ComputerActions({ extensions(id) }, { workflows(id) }, store::openScreen, voice = { voice = id }, network = { network = id }, mcp = { mcp = id }, color = { coloring = id },
                            rename = { naming = Naming("Computer name", state.hello?.text("name") ?: state.computer.name, "Leave it empty to use the hostname.",
                                store::setComputerName) },
                            ask = inAccount?.let { c -> { ask(c) } }, revoke = inAccount?.takeIf { it.isGranted }?.let { c -> { confirmRevoke = c } }) {
                            confirmForget = state
                        })
                }
            }
            // Account computers this phone isn't set up for yet.
            for (computer in app.cloudComputers.filter { c -> app.computers.none { it.id == c.computerId } }) CardSection {
                row {
                    if (app.isOlderCopy(computer)) OlderCopyRow(computer)
                    else AccountComputerRow(computer, app.access[computer.computerId]?.code,
                        asking = computer.computerId in app.asking, ask = { ask(computer) }, revoke = { confirmRevoke = computer })
                }
            }
            if (signedIn) CloudSettings(app, accounts)
            CardSection(footer = if (signedIn) "Computers in your account need your OK on the computer before this phone can use them."
                else "Each bot runs on its own computer. Sign in to see the computers in your account.") {
                row {
                    Row(Modifier.fillMaxWidth().plainButton(action = pair), verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
                        Symbol("qrcode.viewfinder", size = 20.dp, tint = Palette.text)
                        Text(tr("Pair a computer"), style = Type.body, color = Palette.text)
                    }
                }
            }
        } }
    }
    val voiceState = states.firstOrNull { it.computer.id == voice }
    CodyncSheet(voiceState, { voice = null }) { state -> accounts.store(state.computer.id)?.let { VoiceChatSettings(state, it) } }
    val networkState = states.firstOrNull { it.computer.id == network }
    CodyncSheet(networkState?.network?.let { networkState to it }, { network = null }) { (state, view) ->
        accounts.store(state.computer.id)?.let { NetworkSheet(view, it) }
    }
    NameDialog(naming, "Name", { naming = null }, { it.take(CLOUD_NAME_LIMIT) }) { it.trim() }
    CodyncSheet(accounts.store(mcp), { mcp = null }) { McpAccessSheet(it) }
    val recoloring = lastOf(coloring)
    SwatchPanel(coloring != null, states.firstOrNull { it.computer.id == coloring }?.computer?.color, { coloring = null }) {
        accounts.store(recoloring)?.setColor(it)
    }
    val forgetting = confirmForget
    ConfirmationDialog(tr("Remove {name}?").replace("{name}", forgetting?.computer?.name.orEmpty()), forgetting != null, { confirmForget = null },
        "Its bots and conversations stay on that computer. You can pair again any time.") {
        listOfNotNull(forgetting?.let { target -> DialogAction("Remove", destructive = true) { accounts.removeComputer(target.computer.id) } })
    }
    ConfirmationDialog(fill(tr("Revoke this phone's access to {name}?"), "name" to confirmRevoke?.name.orEmpty()), confirmRevoke != null, { confirmRevoke = null },
        "You can ask for access again; the computer will show a new code to confirm.") {
        listOfNotNull(confirmRevoke?.let { target -> DialogAction("Revoke", destructive = true) { accounts.revokeAccess(target.computerId) } })
    }
}

/** What the paired computer's row and its menu open; `revoke` is set when this phone's account access can be revoked. */
private class ComputerActions(val extensions: () -> Unit, val workflows: () -> Unit, val screen: () -> Unit, val voice: () -> Unit, val network: () -> Unit,
    val mcp: () -> Unit, val color: () -> Unit,
    val rename: () -> Unit, val ask: (() -> Unit)?, val revoke: (() -> Unit)?, val remove: () -> Unit)

/**
 * The paired computer as the rows of its card: its connection and whether it's in the account, then
 * Extensions, Voice chat (its keys live on the computer), Computer use and Remote screen (what it can do, and why not), Network, MCP access (list and revoke), how long it keeps
 * threads, whether a turn every agent rests for goes out again once one resets, whether it sends push alerts here
 * (saved with the computer, so another account's computer keeps its own), how it's reached, the Codync it runs
 * (and its update) and, for a stale pairing, Remove (iOS `ComputerRows`).
 */
private fun CardRows.computerRows(state: AppState, store: AppStore, inAccount: Boolean, stale: Boolean, code: String?, signedIn: Boolean, actions: ComputerActions) {
    row { ComputerSummary(state, inAccount, stale, code, actions) }
    if (state.connection is LinkState.Ready) {
        row { RowLabel("Extensions", "square.grid.2x2", chevron = true, modifier = Modifier.plainButton(action = actions.extensions)) }
        if (state.offersWorkflows) row { WorkflowsComputerRow(state, online = true, action = actions.workflows) }
        row { RowLabel("Voice chat", "waveform", chevron = true, modifier = Modifier.plainButton(action = actions.voice)) }
        state.screen?.let { capabilityRows(it, actions.screen) }
        if (state.network?.shown == true) row { RowLabel("Network", NETWORK_ICON, chevron = true, modifier = Modifier.plainButton(action = actions.network)) }
        if (state.mcpAccess) row {
            RowLabel("MCP access", "key", chevron = true, modifier = Modifier.plainButton(action = actions.mcp))
        }
        threadKeepDays(state.hello)?.let { days -> row { DeleteOldThreadsRow(days, store::setThreadKeepDays) } }
        autoResend(state.hello)?.let { on -> row { AutoResendRow(on, store::setAutoResend) } }
    }
    if (state.connection !is LinkState.Ready && state.offersWorkflows) row { WorkflowsComputerRow(state, online = false, action = {}) }
    if (BuildConfig.PUSH_CONFIGURED) row {
        ComputerNotificationsRow(state.computer.notificationLevel, state.hello?.let { state.notificationLevels }, store::notificationLevel)
    }
    row { ConnectionRow(state.computer, store) }
    if (canAddToAccount(signedIn, state)) row { AddToAccount(store) }
    // Kept while an update asked from here restarts the computer: its spinner says it's updating.
    if ((state.connection is LinkState.Ready || state.isUpdating) && state.hello != null) row { CodyncVersionRow(state, store::requestHostUpdate) }
    if (stale && !inAccount) row { RowLabel("Remove", "trash", Palette.danger, modifier = Modifier.plainButton(action = actions.remove)) }
}

/** What bots and viewers can do with this computer's screen; a tap on the second opens it. */
private fun CardRows.capabilityRows(screen: ScreenState, open: () -> Unit) {
    if (screen.capability(ScreenCapability.COMPUTER_USE) != null) row {
        CapabilityRow("Computer use", "cursorarrow.motionlines", screen.capabilityLine(ScreenCapability.COMPUTER_USE, translator()))
    }
    row {
        val remote = screen.capabilityLine(ScreenCapability.REMOTE_SCREEN, translator())
        // Nothing to open where it can't be viewed.
        val opens = remote?.opens != false
        CapabilityRow("Remote screen", "display", remote, chevron = opens, modifier = Modifier.plainButton(enabled = opens, action = open))
    }
}

/** The width of a row's icon, which the words under its title start beside. */
private val ROW_ICON = 26.dp

/** One thing the computer can do, how it is, and under them why it isn't ready (iOS `CapabilityRow`). */
@Composable private fun CapabilityRow(title: String, icon: String, line: CapabilityLine?, modifier: Modifier = Modifier, chevron: Boolean = false) {
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
            Box(Modifier.width(ROW_ICON), contentAlignment = Alignment.Center) { Symbol(icon, size = 20.dp, tint = Palette.text) }
            Text(tr(title), Modifier.weight(1f), style = Type.body, color = Palette.text)
            if (line != null) Text(tr(line.value), style = Type.body, color = Palette.secondary, maxLines = 1)
            if (chevron) Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
        }
        line?.why?.let { Text(it, Modifier.padding(start = ROW_ICON + Space.s12), style = Type.footnote, color = Palette.secondary) }
    }
}

/** Workflows for this computer. Offline, or before hello offers them, the row only explains the link. */
@Composable private fun WorkflowsComputerRow(state: AppState, online: Boolean, action: () -> Unit) {
    Column(Modifier.fillMaxWidth().plainButton(enabled = online, action = action), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
            Symbol("workflow", size = 20.dp, tint = Palette.text)
            Text(tr("Workflows"), Modifier.weight(1f), style = Type.body, color = Palette.text)
            if (online) Symbol("chevron.right", size = 14.dp, tint = Palette.tertiary)
        }
        if (!online) Text(tr(computerStatusText(state, stale = false)), style = Type.footnote, color = Palette.secondary)
    }
}

/** Name, connection, and an access request when this phone can't reach the computer; a long press opens its menu. */
@Composable private fun ComputerSummary(state: AppState, inAccount: Boolean, stale: Boolean, code: String?, actions: ComputerActions) {
    val computer = state.computer
    val cloud = state.cloudHosting
    val link = state.connection
    val online = link is LinkState.Ready
    val detail = if (link is LinkState.Ready) {
        val count = state.bots.count { !it.deleted && it.kind != "group" }
        fill(tr(if (count == 1) "{count} bot" else "{count} bots"), "count" to "$count") + " · " + tr(routeLabel(link.route, computer.cloud))
    } else tr(computerStatusText(state, stale))
    Column(Modifier.fillMaxWidth().contextActions(items = {
        listOfNotNull(
            MenuItem("Color", icon = "paintpalette", action = actions.color),
            if (canRename(state)) MenuItem("Rename…", icon = "pencil", action = actions.rename) else null,
            if (online) MenuItem("Extensions", icon = "square.grid.2x2", action = actions.extensions) else null,
            if (online && state.offersWorkflows) MenuItem("Workflows", icon = "workflow", action = actions.workflows) else null,
            if (online) MenuItem("Voice chat", icon = "waveform", action = actions.voice) else null,
            if (online && state.screen != null) MenuItem("Remote screen", icon = "display", action = actions.screen) else null,
            if (online && state.network?.shown == true) MenuItem("Network", icon = NETWORK_ICON, action = actions.network) else null,
            actions.revoke?.let { MenuItem("Revoke this phone's access", icon = "lock.slash", destructive = true, divider = true, action = it) },
            if (!inAccount) MenuItem("Remove", icon = "trash", destructive = true, divider = actions.revoke == null, action = actions.remove) else null,
        )
    }), verticalArrangement = Arrangement.spacedBy(Space.s6)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
            ComputerBadge(state.hello?.text("device"), 32.dp, computer.color)
            Text(state.hello?.text("name") ?: computer.name, Modifier.weight(1f), style = Type.body.semibold, color = Palette.text)
            if (inAccount) Symbol("person.crop.circle.badge.checkmark", size = 20.dp, tint = Palette.tertiary, contentDescription = tr("In your account"))
        }
        if (cloud != null) Text(cloud.runsOn(), style = Type.footnote, color = Palette.secondary)
        val unreachable = state.unreachable
        val ink = when {
            !unreachable -> Palette.secondary
            cloud?.failed == true -> Palette.danger
            else -> Palette.warning
        }
        Text(detail, style = Type.footnote, color = ink)
        if (unreachable && actions.ask != null) {
            SecondaryButton(if (code != null) "Show code" else "Ask for access", action = actions.ask)
        }
    }
}

/** The Codync the computer runs, and its update when one is due (iOS `CodyncVersionRow`). */
@Composable private fun CodyncVersionRow(state: AppState, update: () -> Unit) {
    val line = state.hostVersionLine(rememberHostUpdateNow(state.hostUpdate)) ?: return
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.width(ROW_ICON), contentAlignment = Alignment.Center) { Symbol("arrow.down.circle", size = 20.dp, tint = Palette.text) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                Text("Codync", style = Type.body, color = Palette.text)
                Text(line.version, style = Type.body, color = Palette.secondary)
            }
            if (line.detail.isNotEmpty()) Text(line.detail.map { tr(it) }.joinToString(" "), style = Type.footnote,
                color = if (line.warns) Palette.warning else Palette.secondary)
        }
        when (val accessory = line.accessory) {
            HostVersionLine.Accessory.Updating -> Spinner(16.dp)
            is HostVersionLine.Accessory.Button -> PrimaryButton(accessory.title, action = update)
            null -> {}
        }
    }
}

private const val NETWORK_ICON = "codync.network"

/** A computer in no account: adding it lets this phone reach it from anywhere. The computer confirms. */
@Composable private fun AddToAccount(store: AppStore) {
    val accounts = LocalAccounts.current ?: return
    val context by accounts.state.collectAsState()
    val check = context.addingToAccount[store.id]
    Row(Modifier.fillMaxWidth().plainButton(enabled = check == null) { accounts.addToAccount(store) },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.width(ROW_ICON), contentAlignment = Alignment.Center) {
            if (check != null) Spinner(18.dp) else Symbol("person.crop.circle.badge.plus", size = 20.dp, tint = Palette.text)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            if (check != null) Text(tr("Confirm on the computer. It shows {code}.").replace("{code}", check), style = Type.footnote, color = Palette.secondary)
            else {
                Text(tr("Add to account"), style = Type.body, color = Palette.text)
                Text(tr("Reach this computer from anywhere, not only over Wi-Fi or Tailscale."), style = Type.footnote, color = Palette.secondary)
            }
        }
    }
}

/**
 * How this phone reaches the computer: the short name on the row, the whole route in the menu. With no relay (a
 * computer in no account) there's nothing to choose.
 */
@Composable private fun ConnectionRow(computer: Computer, store: AppStore) {
    if (computer.cloud == null) return ConnectionRowContent(ConnectionRoute.DirectOnly, null, chevron = false)
    DropdownMenu({ ConnectionRoute.entries.map { route -> MenuItem(routeTitle(route, computer.cloud), icon = route.icon, selected = route == computer.route) { store.setRoute(route) } } },
        Modifier.fillMaxWidth(), label = "Connection") {
        ConnectionRowContent(computer.route, computer.cloud, chevron = true)
    }
}

/** How long the computer keeps a thread after it last finished (iOS `ThreadKeepRow`): never, or so many days. */
@Composable private fun DeleteOldThreadsRow(days: Int, choose: (Int) -> Unit) {
    val choices = threadKeepChoices(days)
    val current = choices.first { it.first == days }.second
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        DropdownMenu({ choices.map { (value, title) -> MenuItem(title, selected = value == days) { choose(value) } } }, Modifier.fillMaxWidth(),
            label = "Delete old threads") {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
                Box(Modifier.width(ROW_ICON), contentAlignment = Alignment.Center) { Symbol("clock.arrow.circlepath", size = 20.dp, tint = Palette.text) }
                Text(tr("Delete old threads"), Modifier.weight(1f), style = Type.body, color = Palette.text)
                Text(tr(current), style = Type.body, color = Palette.secondary, maxLines = 1)
                Symbol("chevron.down", size = 13.dp, tint = Palette.tertiary)
            }
        }
        Text(tr("Counts from when a thread last finished. Its chat and its own folder are deleted with it."), Modifier.padding(start = ROW_ICON + Space.s12),
            style = Type.footnote, color = Palette.secondary)
    }
}

/** *Resend when the limit resets* (iOS `AutoResendRow`): a turn every agent of a bot rests for goes out again by itself once
 *  the first one resets, as its notice says; off, it tries the agent that recovers first. On by default. */
@Composable private fun AutoResendRow(on: Boolean, change: (Boolean) -> Unit) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        CodyncSwitch(on, change, Modifier.fillMaxWidth()) {
            Box(Modifier.width(ROW_ICON), contentAlignment = Alignment.Center) { Symbol("arrow.clockwise", size = 20.dp, tint = Palette.text) }
            Text(tr("Resend when the limit resets"), Modifier.weight(1f), style = Type.body, color = Palette.text)
        }
        Text(tr("When every agent of a bot is out of usage, its message waits and goes out again once the first limit resets. Off: it tries the agent that recovers first."), Modifier.padding(start = ROW_ICON + Space.s12),
            style = Type.footnote, color = Palette.secondary)
    }
}

@Composable private fun ConnectionRowContent(route: ConnectionRoute, cloud: String?, chevron: Boolean) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.width(ROW_ICON), contentAlignment = Alignment.Center) { Symbol(route.icon, size = 20.dp, tint = Palette.text) }
        Text(tr("Connection"), Modifier.weight(1f), style = Type.body, color = Palette.text)
        Text(tr(routeShortTitle(route, cloud)), style = Type.body, color = Palette.secondary, maxLines = 1)
        if (chevron) Symbol("chevron.down", size = 13.dp, tint = Palette.tertiary)
    }
}

/**
 * A computer in the account that this phone can't use yet; [asking] while this phone's request is on its way to it.
 * [revoke] takes back an earlier install's approval first; without it, asking offers to replace that approval. A cloud
 * computer approves by itself: no code to check, and asleep isn't offline.
 */
@Composable internal fun AccountComputerRow(computer: CloudComputer, code: String?, asking: Boolean, ask: () -> Unit,
    revoke: (() -> Unit)? = null) {
    val cloud = computer.cloud
    val online = cloud?.offlineText ?: if (computer.online == true) "Online" else "Offline"
    val detail = when {
        cloud != null && asking -> tr("Connecting to {name}…").replace("{name}", computer.name)
        code != null -> "Waiting for your OK on the computer · $code"
        computer.isGranted && revoke != null -> "Approved for an earlier install of Codync. Revoke it, then ask again."
        computer.access == "pending" -> "${tr(online)} · ${tr("A request is waiting")}"
        cloud != null -> tr(online)
        else -> "${tr(online)} · ${tr("In your account")}"
    }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.graphicsLayer { alpha = 0.5f }) { ComputerBadge(computer.device, 40.dp) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(computer.name, style = Type.body.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (cloud != null) Text(cloud.runsOn(), style = Type.footnote, color = Palette.secondary)
            Text(tr(detail), style = Type.subheadline, color = if (cloud?.failed == true) Palette.danger else Palette.secondary,
                maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        when {
            cloud != null && asking -> Spinner()
            code != null -> SecondaryButton("Code", action = ask)
            computer.isGranted && revoke != null -> SecondaryButton("Revoke", action = revoke)
            else -> SecondaryButton("Ask for access", enabled = !asking, action = ask)
        }
    }
}

/** An older account identity stays visible; only account management can remove it. */
@Composable private fun OlderCopyRow(computer: CloudComputer) {
    val seen = computer.lastSeenAt?.let { fill(tr("Older copy of this computer · last seen {when}"), "when" to RelativeTime.day(it, yesterday = tr("Yesterday"))) }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.graphicsLayer { alpha = 0.35f }) { ComputerBadge(computer.device, 40.dp) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(computer.name, style = Type.body.semibold, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(seen ?: tr("Older copy of this computer"), style = Type.subheadline, color = Palette.tertiary, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** A computer's icon showing what it is (laptop, Mac mini, Linux…) in the color picked for it, as CodyncUI `ComputerBadge`. */
@Composable internal fun ComputerBadge(device: String?, size: Dp, color: String? = null) {
    val tint = color?.let(AvatarPalette::tint) ?: Palette.text
    Box(Modifier.size(size), contentAlignment = Alignment.Center) {
        if (device == "linux") Symbol("computer.linux", size = size * 0.55f, tint = tint)
        else Symbol(computerSymbol(device), size = size * 0.6f, tint = tint)
    }
}

/** The computer color choices over the dimmed app: a grid of colored dots, the current one checked. */
@Composable internal fun SwatchPanel(isPresented: Boolean, selected: String?, close: () -> Unit, pick: (String) -> Unit) {
    val visible = remember { MutableTransitionState(false) }
    visible.targetState = isPresented
    if (!visible.currentState && !visible.targetState) return
    BackHandler(isPresented, close)
    val title = tr("Color")
    Overlay {
        AnimatedVisibility(visible, enter = fadeIn(Motion.layout()), exit = fadeOut(Motion.fade())) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                ModalDim(Palette.scrim, close)
                Column(Modifier.graphicsLayer { shadowElevation = 24f; shape = RoundedRectangle(Radius.xl); clip = true }.background(Palette.bubbleAgent)
                    .keepsTaps().semantics { paneTitle = title }.padding(Space.s14),
                    verticalArrangement = Arrangement.spacedBy(Space.s10)) {
                    for (swatches in AvatarPalette.colors.entries.chunked(6)) Row(horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
                        for ((id, hex) in swatches) Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) {
                            val name = tr(id.replaceFirstChar(Char::uppercase))
                            Box(Modifier.size(32.dp).clip(Capsule()).background(Color(hex)).clickable(role = Role.RadioButton) { close(); pick(id) }
                                .semantics { contentDescription = name; this.selected = id == selected },
                                contentAlignment = Alignment.Center) {
                                if (id == selected) Symbol("checkmark", size = 13.dp, tint = Palette.white)
                            }
                        }
                    }
                }
            }
        }
    }
}

private val ConnectionRoute.icon get() = when (this) {
    ConnectionRoute.Automatic -> "arrow.triangle.branch"
    ConnectionRoute.CloudflareFirst -> "cloud"
    ConnectionRoute.DirectOnly -> "wifi"
}

internal fun computerSymbol(device: String?): String = when (device) {
    "laptop" -> "laptopcomputer"
    "macmini" -> "macmini"
    "macstudio" -> "macstudio"
    "macpro" -> "macpro.gen3"
    "linux" -> "computer.linux"
    "cloud" -> "cloud"
    else -> "desktopcomputer"
}
