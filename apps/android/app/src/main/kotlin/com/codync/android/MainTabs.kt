package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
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
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.zIndex
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.ComputerSelection
import com.codync.android.core.MergedBot
import com.codync.android.core.NotificationDot
import com.codync.android.core.highestDot
import com.codync.android.core.threadsDot
import com.codync.android.design.*
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.emptyFlow

internal enum class AppTab { Bots, Threads, More }

/** The drawer at the left of Bots and More, and the button to it. */
private const val BOT_LIST = "Bot list"

/**
 * The row of tabs over Bots, Threads and More (at [extensions]), with the bot list in the [drawer] at their left (iOS
 * `RootView.tabs`): every tab stays alive, and the row gives way to a keyboard, to a page over the Bots tab's chat and to a thread,
 * whose own way back is at the top.
 */
@Composable internal fun MainTabs(app: AccountContext, states: List<AppState>, accounts: AccountStore, account: () -> Unit, manage: () -> Unit,
    newBot: (String) -> Unit, newGroup: (String) -> Unit, edit: (String, Bot) -> Unit, extensions: ExtensionsPlace, onExtensions: (ExtensionsPlace) -> Unit,
    tab: AppTab, onTab: (AppTab) -> Unit, drawer: Drawer = rememberDrawer(), chat: @Composable (AppState, ChatOnTabs) -> Unit) {
    val context = LocalContext.current
    var hidden by remember { mutableStateOf(RosterComputers.hidden(context)) }
    val shownIds = ComputerSelection(states.map { it.computer.id }, hidden).shown
    // What the lists and the extensions are drawn from: a bot's reply coming in changes nothing there.
    val plain = rememberUnchanged(states.map(AppState::withoutRows))
    val listed = rememberUnchanged(plain.withEachGroupOnce(shownIds))
    val create = remember(app, plain, newBot, newGroup) { newChats(app, plain, newBot, newGroup) }
    val chats = botsTabChats(app, accounts, states, listed, shownIds)
    val own = chats.firstOrNull()
    // A thread chat open over the Threads tab.
    var thread by remember { mutableStateOf<ThreadsRoute?>(null) }
    // The conversation opened from a thread on the Threads tab: Back from it returns to that thread, still open there.
    var fromThread by remember { mutableStateOf<ShownChat?>(null) }
    if (tab == AppTab.Threads && thread != null && chats.size > 1) fromThread = chats.last()
    else if (fromThread !in chats) fromThread = null
    val back = {
        if (chats.last() == fromThread) onTab(AppTab.Threads)
        accounts.closeChat()
    }
    val covering = when (tab) {
        AppTab.Bots -> chats.size > 1
        AppTab.Threads -> thread != null
        AppTab.More -> false
    }
    // The computers the bot list leaves out and each one's section order (the list loads it), which Threads follows too.
    val sectionOrders = remember(app.contextId) { mutableStateMapOf<String, List<String>>() }
    // The bot list's layout and, with Group by computer off, how its computers' bots interleave: Threads follows them too.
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
    // The Bots tab's chat counts itself.
    if (tab != AppTab.Bots) AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(if (tab == AppTab.Threads) AnalyticsScreen.AllWork else AnalyticsScreen.More))
    val taps = remember { MutableSharedFlow<Unit>(extraBufferCapacity = 1) }
    // The tab in front, tapped again, goes back to its first page; there already, to the start of its list (iOS `RootView.choose`).
    val pick: (AppTab) -> Unit = { picked ->
        when {
            picked != tab -> onTab(picked)
            picked == AppTab.More && extensions.page != ExtensionsPage.Cards -> onExtensions(extensions.copy(page = ExtensionsPage.Cards))
            else -> taps.tryEmit(Unit)
        }
    }
    val density = LocalDensity.current
    val typing = keyboardUp()
    val gap = tabRowGap()
    val room = gap + TAB_ROW_HEIGHT
    // The chat has what waits for access over its box; every other page over the row.
    val waiting = app.access.isNotEmpty() && (tab != AppTab.Bots || own == null)
    var waitingHeight by remember { mutableStateOf(0.dp) }
    // Over the cards' search box, where that shows.
    val searching = tab == AppTab.More && extensions.page == ExtensionsPage.Cards && extensions.shown(plain, app) != null
    // A list's last row scrolls clear of the row, of the fade over it and of what waits there.
    val barSpace = room + Space.s32 + if (waiting) waitingHeight + Space.s8 else 0.dp
    // Every bot the drawer lists: the button that opens it speaks for those whose chat the Bots tab doesn't have.
    val bots = listed.filter { it.computer.id in shownIds }.flatMap { state -> roster(state.bots).map { MergedBot(state.computer.id, it) } }
    val others = bots.filterNot { it.isIn(own) }.highestDot { it.bot.dot }
    val listButton: @Composable () -> Unit = { DrawerButton(BOT_LIST, others, drawer::open) }
    val outdated = rememberUnchanged(plain.outdated(shownIds, own?.computerId))
    // Threads keeps nothing there, and over a tab's first page a swipe is Back.
    val swipes = when (tab) {
        AppTab.Bots -> !covering
        AppTab.Threads -> false
        AppTab.More -> extensions.page == ExtensionsPage.Cards
    }
    DrawerStage(drawer, BOT_LIST, swipes, panel = {
        // What opens over the list closes with it.
        CompositionLocalProvider(LocalTabShown provides drawer.isOpen) {
            if (drawer.isOpen) AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Bots))
            Column {
                Box(Modifier.weight(1f)) {
                    BotListView(app, listed, accounts, drawer, own.takeIf { tab == AppTab.Bots }, account, manage, create, edit,
                        hidden, filter.setHidden, sectionOrders, byComputer, { byComputer = it; BotListLayout.setByComputer(context, it) },
                        mergedOrder) { mergedOrder = it; MergedBotOrder.save(context, app.contextId, it) }
                }
                AccessBanners(app, accounts, app.access.isNotEmpty(), Modifier.navigationBarsPadding().padding(bottom = Space.s8))
            }
        }
    }) {
        Box(Modifier.fillMaxSize()) {
            TabLayer(tab == AppTab.Bots, taps) {
                BotsTab(chats, states, ChatOnTabs(listButton, room, notices = { NoticesOverChat(outdated, accounts) },
                    requests = { AccessBanners(app, accounts, app.access.isNotEmpty(), Modifier.padding(bottom = Space.s8)) }), back, none = {
                    if (app.removedChat != null) RemovedComputerPage(listButton, barSpace)
                    else NoChatPage(app, states, shownIds, outdated, accounts, listButton, create, manage, barSpace)
                }, chat)
            }
            TabLayer(tab == AppTab.Threads, taps) { ThreadsView(app, account, threads, filter, accounts, barSpace, thread) { thread = it } }
            TabLayer(tab == AppTab.More, taps) { ExtensionsTab(app, listButton, plain, accounts, extensions, onExtensions, barSpace) }
            // Over the layer in front, which is raised itself.
            Box(Modifier.fillMaxSize().zIndex(2f)) {
                AnimatedVisibility(!covering, Modifier.align(Alignment.BottomCenter), fadeIn(Motion.fade()), fadeOut(Motion.fade())) {
                    // The pages of the other two bring their own.
                    if (tab == AppTab.Threads) TabRowGround(gap)
                }
                AccessBanners(app, accounts, waiting && !covering, Modifier.align(Alignment.BottomCenter)
                    .then(if (searching) Modifier.overKeyboard(room).padding(bottom = SEARCH_ROOM) else Modifier).padding(bottom = room + Space.s8)) {
                    waitingHeight = with(density) { it.toDp() }
                }
                AnimatedVisibility(!covering && !typing, Modifier.align(Alignment.BottomCenter).padding(bottom = gap),
                    fadeIn(Motion.fade()) + slideInVertically(Motion.layoutOffset) { it }, fadeOut(Motion.fade()) + slideOutVertically(Motion.layoutOffset) { it }) {
                    // A dot, no count: what waits on a tab behind the one in front. On More the button to the list has the other bots.
                    val botsDot = when (tab) {
                        AppTab.Bots -> null
                        AppTab.Threads -> bots.highestDot { it.bot.dot }
                        AppTab.More -> bots.firstOrNull { it.isIn(own) }?.bot?.dot
                    }
                    val threadDot = threadsDot(threads) { it.bot }.takeIf { tab != AppTab.Threads }
                    val extensionsDot = NotificationDot.NeedsYou.takeIf { tab != AppTab.More && plain.any(AppState::runWaits) }
                    TabRow(tab, listOf(TabItem(AppTab.Bots, "Bots", "bot", dot = tabDot(botsDot)),
                        TabItem(AppTab.Threads, "Threads", "checklist", "checklist.bold", tabDot(threadDot)),
                        TabItem(AppTab.More, "More", "circle.grid.2x2", "circle.grid.2x2.fill", tabDot(extensionsDot))), pick)
                }
            }
        }
    }
}

/**
 * The requests for access that still wait after their sheet closed, with the code to check, until the computer answers (iOS
 * `AccessBanners`). What is around them makes room for them as they come and go; [measured] hears how high they are.
 */
@Composable private fun AccessBanners(app: AccountContext, accounts: AccountStore, visible: Boolean, modifier: Modifier = Modifier, measured: (Int) -> Unit = {}) {
    val tickets = lastOf(app.access.values.sortedBy { it.requestId }.ifEmpty { null }).orEmpty()
    AnimatedVisibility(visible, modifier, fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize), fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
        Column(Modifier.onSizeChanged { measured(it.height) }, verticalArrangement = Arrangement.spacedBy(Space.s8)) {
            for (ticket in tickets) key(ticket.computerId) {
                AccessBanner(ticket, app.cloudComputers.firstOrNull { it.computerId == ticket.computerId }?.name ?: tr("Your computer"),
                    cloud = app.cloudOf(ticket.computerId) != null) { accounts.cancelAccess(ticket.computerId) }
            }
        }
    }
}

/** One tab's content, which knows whether it shows ([LocalTabShown]), hears the [taps] that ask for its start and rests behind
 *  another; as it hides, a field in it lets go of the keyboard. */
@Composable internal fun TabLayer(selected: Boolean, taps: Flow<Unit> = emptyFlow(), content: @Composable () -> Unit) {
    Box(Modifier.fillMaxSize().tabLayer(selected)) {
        CompositionLocalProvider(LocalTabShown provides selected, LocalStandsStill provides !selected, LocalTabTaps provides taps) {
            OnLeave(LocalFocusManager.current) { it.clearFocus() }
            content()
        }
    }
}

private val LocalTabTaps = staticCompositionLocalOf<Flow<Unit>> { emptyFlow() }

/** Runs [scroll] as the tab this page is in, already in front, is tapped again: back to the page's start (iOS `toStart`). */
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
