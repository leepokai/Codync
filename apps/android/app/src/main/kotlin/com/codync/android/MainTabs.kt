package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.zIndex
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.ComputerSelection
import com.codync.android.core.NotificationDot
import com.codync.android.core.highestDot
import com.codync.android.core.threadsDot
import com.codync.android.design.*
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.emptyFlow

internal enum class AppTab { Bots, Threads, Extensions }

/**
 * The row of tabs over Bots, Threads and Extensions (at [extensions]), as iOS `RootView.tabs`: every tab stays alive, and the row
 * gives way to a keyboard and to a conversation or a thread, whose own way back is at the top.
 */
@Composable internal fun MainTabs(app: AccountContext, states: List<AppState>, accounts: AccountStore, account: () -> Unit, manage: () -> Unit,
    newBot: (String) -> Unit, newGroup: (String) -> Unit, edit: (String, Bot) -> Unit, extensions: ExtensionsPlace, onExtensions: (ExtensionsPlace) -> Unit,
    tab: AppTab, onTab: (AppTab) -> Unit, chat: @Composable (AppState) -> Unit) {
    // The open chat, on whichever computer it lives (one at a time).
    val open = states.firstOrNull { it.selectedBot != null }
    val context = LocalContext.current
    var hidden by remember { mutableStateOf(RosterComputers.hidden(context)) }
    val shownIds = ComputerSelection(states.map { it.computer.id }, hidden).shown
    // What the lists and the extensions are drawn from: a bot's reply coming in changes nothing there.
    val plain = rememberUnchanged(states.map(AppState::withoutRows))
    val listed = rememberUnchanged(plain.withEachGroupOnce(shownIds))
    val create = remember(app, plain, newBot, newGroup) { newChats(app, plain, newBot, newGroup) }
    // A thread chat open over the Threads tab.
    var thread by remember { mutableStateOf<ThreadsRoute?>(null) }
    val covering = open != null || app.removedChat || (tab == AppTab.Threads && thread != null)
    // The conversation opened from a thread on the Threads tab: closing it, whichever way, returns to that thread, still
    // open there.
    var fromThread by remember { mutableStateOf<String?>(null) }
    val shownId = open?.selectedBot
    if (tab == AppTab.Threads && thread != null && open?.bots?.any { it.id == shownId && it.conversation != null } == true) fromThread = shownId
    else if (fromThread != null && shownId != fromThread) {
        fromThread = null
        if (shownId == null) onTab(AppTab.Threads)
    }
    // Opening a bot (notification, widget, link) always lands on the Bots tab.
    if (open != null && tab != AppTab.Bots) onTab(AppTab.Bots)
    // The computers the Bots tab leaves out and each one's section order (the Bots tab loads it), which Threads follows too.
    val sectionOrders = remember(app.contextId) { mutableStateMapOf<String, List<String>>() }
    // The Bots tab's layout and, with Group by computer off, how its computers' bots interleave: Threads follows them too.
    var byComputer by remember { mutableStateOf(BotListLayout.byComputer(context)) }
    var mergedOrder by remember(app.contextId) { mutableStateOf(MergedBotOrder.load(context, app.contextId)) }
    // An open thread's page shows its rows; the list alone doesn't.
    val threadStates = if (thread == null) listed else states
    val threads by remember(threadStates, shownIds, byComputer, mergedOrder) { derivedStateOf {
        threadRoster(threadStates.filter { it.computer.id in shownIds }, mergedOrder.takeUnless { byComputer }) { sectionOrders[SectionOrders.key(app.contextId, it)].orEmpty() }
    } }
    // A notification's thread, opened over the Threads tab once its computer has it (a cold launch syncs first): from
    // the list (its older threads too), else straight from that computer, which the tab's filter may hide.
    val linked = app.threadLink?.let { link ->
        val work = threads.firstOrNull { it.state.computer.id == link.computerId && it.bot.id == link.botId }?.bot?.work
            ?: states.firstOrNull { it.computer.id == link.computerId }?.bots?.firstOrNull { it.id == link.botId }?.work
        work?.firstOrNull { it.thread == link.threadId }?.let { ThreadRef(link.computerId, link.botId, it.id) }
    }
    LaunchedEffect(linked) {
        if (linked == null) return@LaunchedEffect
        thread = linked
        accounts.threadLinkOpened()
    }
    val filter = remember(listed, hidden, shownIds, manage) { ComputerFilter(listed, hidden, { hidden = it; RosterComputers.setHidden(context, it) },
        { for (state in listed) if (state.computer.id in shownIds) accounts.store(state.computer.id)?.reconnect() }, manage) }
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(when (tab) {
        AppTab.Bots -> AnalyticsScreen.Bots
        AppTab.Threads -> AnalyticsScreen.AllWork
        AppTab.Extensions -> AnalyticsScreen.Extensions
    }))
    val taps = remember { MutableSharedFlow<Unit>(extraBufferCapacity = 1) }
    // The tab in front, tapped again, goes back to its first page; there already, to the start of its list (iOS `RootView.choose`).
    val pick: (AppTab) -> Unit = { picked ->
        when {
            picked != tab -> onTab(picked)
            picked == AppTab.Extensions && extensions.page != ExtensionsPage.Cards -> onExtensions(extensions.copy(page = ExtensionsPage.Cards))
            else -> taps.tryEmit(Unit)
        }
    }
    val density = LocalDensity.current
    val typing = keyboardUp()
    val gap = tabRowGap()
    val room = gap + TAB_ROW_HEIGHT
    // Access requests still waiting after their sheet closed: the code to check, until the computer answers.
    val tickets = app.access.values.sortedBy { it.requestId }
    var ticketsHeight by remember { mutableStateOf(0.dp) }
    // Over the cards' search box, where that shows.
    val searching = tab == AppTab.Extensions && extensions.page == ExtensionsPage.Cards && extensions.shown(plain, app) != null
    // A list's last row scrolls clear of the row, of the fade over it and of what waits there.
    val barSpace = room + Space.s32 + if (tickets.isEmpty()) 0.dp else ticketsHeight
    Box(Modifier.fillMaxSize()) {
        TabLayer(tab == AppTab.Bots, taps) {
            // A chat's entry names its computer and bot; it keeps its state while sliding away.
            var shown by remember { mutableStateOf<AppState?>(null) }
            if (open != null) shown = open
            // Under a conversation between bots, the chat it was opened from.
            val under = open?.let { chat -> chat.backTo?.let { chat.copy(selectedBot = it, backTo = null) } }
            NavStack(listOfNotNull(
                "roster",
                under?.let { "${it.computer.id}/${it.selectedBot}" },
                open?.let { "${it.computer.id}/${it.selectedBot}" } ?: REMOVED_CHAT.takeIf { app.removedChat },
            ), key = { it }, pop = {
                val back = open?.backTo
                if (back != null) accounts.store(open.computer.id)?.openBot(back)
                else if (open != null || app.removedChat) accounts.openBot(null)
            }) { entry ->
                when {
                    entry == "roster" -> BotListView(app, listed, accounts, account, manage, create, edit, barSpace,
                        hidden, filter.setHidden, sectionOrders, byComputer, { byComputer = it; BotListLayout.setByComputer(context, it) },
                        mergedOrder) { mergedOrder = it; MergedBotOrder.save(context, app.contextId, it) }
                    entry == REMOVED_CHAT -> RemovedComputer { accounts.openBot(null) }
                    else -> (states.firstOrNull { "${it.computer.id}/${it.selectedBot}" == entry }
                        ?: under?.takeIf { "${it.computer.id}/${it.selectedBot}" == entry } ?: shown)?.let { chat(it) }
                }
            }
        }
        TabLayer(tab == AppTab.Threads, taps) { ThreadsView(app, account, threads, filter, accounts, barSpace, thread) { thread = it } }
        TabLayer(tab == AppTab.Extensions, taps) { ExtensionsTab(app, account, plain, accounts, extensions, onExtensions, barSpace) }
        // Over the layer in front, which is raised itself.
        Box(Modifier.fillMaxSize().zIndex(2f)) {
            val enter = fadeIn(Motion.fade()) + slideInVertically(Motion.layoutOffset) { it }
            val exit = fadeOut(Motion.fade()) + slideOutVertically(Motion.layoutOffset) { it }
            AnimatedVisibility(!covering, Modifier.align(Alignment.BottomCenter), fadeIn(Motion.fade()), fadeOut(Motion.fade())) {
                // The pages of Extensions bring their own.
                if (tab != AppTab.Extensions) TabRowGround(gap)
            }
            AnimatedVisibility(tickets.isNotEmpty() && !covering, Modifier.align(Alignment.BottomCenter)
                .then(if (searching) Modifier.overKeyboard(room).padding(bottom = SEARCH_ROOM) else Modifier).padding(bottom = room), enter, exit) {
                Column(Modifier.onSizeChanged { ticketsHeight = with(density) { it.height.toDp() } }.padding(bottom = Space.s8),
                    verticalArrangement = Arrangement.spacedBy(Space.s8)) {
                    for (ticket in tickets) key(ticket.computerId) {
                        AccessBanner(ticket, app.cloudComputers.firstOrNull { it.computerId == ticket.computerId }?.name ?: tr("Your computer"),
                            cloud = app.cloudOf(ticket.computerId) != null) {
                            accounts.cancelAccess(ticket.computerId)
                        }
                    }
                }
            }
            AnimatedVisibility(!covering && !typing, Modifier.align(Alignment.BottomCenter).padding(bottom = gap), enter, exit) {
                // A dot, no count: the highest of the shown bots' chats, and of the threads the user started.
                val botsDot = listed.filter { it.computer.id in shownIds }.flatMap { roster(it.bots) }.highestDot { it.dot }
                val threadDot = threadsDot(threads) { it.bot }
                val extensionsDot = NotificationDot.NeedsYou.takeIf { plain.any { state -> state.workflows.any { it.needsYou } } }
                // In the boxes that draw each icon as large as the iPhone's: Material's keep more room around the drawing.
                TabRow(tab, listOf(TabItem(AppTab.Bots, "Bots", "bot", 26.dp, dot = tabDot(botsDot)),
                    TabItem(AppTab.Threads, "Threads", "checklist", 26.dp, "checklist.bold", tabDot(threadDot)),
                    TabItem(AppTab.Extensions, "Extensions", "square.grid.2x2", 25.dp, "square.grid.2x2.fill", tabDot(extensionsDot))), pick)
            }
        }
    }
}

private const val REMOVED_CHAT = "removed"

/** In place of a chat whose computer was removed meanwhile (iOS `ChatScreen`'s empty state). */
@Composable private fun RemovedComputer(back: () -> Unit) {
    Column(Modifier.fillMaxSize().background(Palette.background).statusBarsPadding()) {
        ScreenHeader(leading = { BackButton(back) })
        EmptyState("desktopcomputer.trianglebadge.exclamationmark", "This computer was removed", Modifier.fillMaxSize())
    }
}

/** One tab's content, which knows whether it shows ([LocalTabShown]) and hears the [taps] that ask for its start. */
@Composable private fun TabLayer(selected: Boolean, taps: Flow<Unit>, content: @Composable () -> Unit) {
    Box(Modifier.fillMaxSize().tabLayer(selected)) { CompositionLocalProvider(LocalTabShown provides selected, LocalTabTaps provides taps, content = content) }
}

private val LocalTabTaps = staticCompositionLocalOf<Flow<Unit>> { emptyFlow() }

/** Runs [scroll] as the tab this list is in, already in front, is tapped again: back to the list's start (iOS `toStart`). */
@Composable internal fun ReturnsToStart(scroll: suspend () -> Unit) {
    val taps = LocalTabTaps.current
    val shown = LocalTabShown.current
    // The latest tap alone, and a finger on the list ends its scroll without ending this.
    LaunchedEffect(taps, shown) { if (shown) taps.collectLatest { scroll() } }
}

/** One tab's content: visible and interactive only while selected; the other sits under it, deaf to touches. */
private fun Modifier.tabLayer(selected: Boolean): Modifier = zIndex(if (selected) 1f else 0f)
    .graphicsLayer { alpha = if (selected) 1f else 0f }
    .then(if (selected) Modifier else Modifier.clearAndSetSemantics {}.pointerInput(Unit) {
        awaitPointerEventScope { while (true) awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() } }
    })

/** A tab's [dot] as the row draws it, said in the user's language; none when all is seen. */
@Composable private fun tabDot(dot: NotificationDot?): TabDot? = dot?.let { TabDot(it.color, tr(it.label), it.accessibilityId) }

/** What is free under the row of tabs: what the system keeps at the end of the window, or a little. */
@Composable internal fun tabRowGap(): Dp = maxOf(Space.s8, WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding())

/** As far up as a keyboard reaches over the [room] of the row of tabs, which gives way to it. */
@Composable internal fun Modifier.overKeyboard(room: Dp): Modifier = windowInsetsPadding(WindowInsets.ime.exclude(WindowInsets(bottom = room)))
