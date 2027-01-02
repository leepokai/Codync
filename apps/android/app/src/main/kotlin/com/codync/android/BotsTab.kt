package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.design.*

/**
 * The Bots tab (iOS `BotsTab`): the chat of the bot opened last, the first of [chats], which stands on the tab as [own] says, then the
 * pages opened over it, which [back] closes one by one. The other bots are in the drawer at its left ([BotListView]). [none]: the page
 * before there is a bot.
 */
@Composable internal fun BotsTab(chats: List<ShownChat>, states: List<AppState>, own: ChatOnTabs, back: () -> Unit, none: @Composable () -> Unit,
    chat: @Composable (AppState, ChatOnTabs) -> Unit) {
    if (chats.isEmpty()) none()
    else NavStack(chats, key = ShownChat::key, pop = back) { page ->
        // A page that slides away keeps its place and its bot, gone or not.
        val at = lastOf(chats.indexOf(page).takeIf { it >= 0 }) ?: 0
        val state = lastOf(states.firstOrNull { it.computer.id == page.computerId }?.takeIf { states.bot(page) != null })
        val under = chats.getOrNull(at - 1)?.takeIf { it.computerId == page.computerId }?.botId
        // Nor is a chat read under the page over it, or in the moment before the one a row opened takes its place.
        if (state != null) CompositionLocalProvider(LocalStandsAside provides (LocalStandsAside.current || page != chats.last())) {
            chat(state.copy(selectedBot = page.botId), if (at == 0) own else ChatOnTabs({ GlassBackButton(back) }, under = under))
        }
    }
}

/** The Bots tab's chats that can show. With none of its own, or once its bot is gone, it goes on with the first of the bots the drawer lists
 *  ([listed], of the [shown] computers, [merged] as that list is): here at once, in the account from then on (iOS `RootView`). None once its computer was removed. */
@Composable internal fun botsTabChats(app: AccountContext, accounts: AccountStore, states: List<AppState>, listed: List<AppState>, shown: List<String>, merged: List<String>?): List<ShownChat> {
    if (app.removedChat != null) return emptyList()
    val own = app.chats.firstOrNull()
    val first = if (own == null || states.isGone(own)) listed.firstBot(shown, merged) else null
    val gone = app.chats.any(states::isGone)
    LaunchedEffect(first, gone) { if (first != null || gone) accounts.leaveGone(first) }
    return (listOfNotNull(first ?: own) + app.chats.drop(1)).filter { states.bot(it) != null }
}

/** What the bot list begins with, on the page the app opens on too: a newer app, and the computers that wait for an update (iOS `UpdateNotices`). */
@Composable private fun UpdateNotices(outdated: List<AppState>, accounts: AccountStore) {
    AppUpdateReminder(Modifier.padding(vertical = Space.s4))
    for (state in outdated) key(state.computer.id) {
        val store = accounts.store(state.computer.id)
        val mismatch = state.mismatch
        if (store != null && mismatch != null) UpdateNeededCard(state, mismatch, store::requestHostUpdate, Modifier.padding(vertical = Space.s4))
    }
}

/** [UpdateNotices] under a chat's header (iOS `NoticesOverChat`). The chat keeps most of the page: more of them scroll, and they give
 *  way to a keyboard. */
@Composable internal fun NoticesOverChat(outdated: List<AppState>, accounts: AccountStore) {
    AnimatedVisibility(!keyboardUp(), enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
        exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
        Column(Modifier.heightIn(max = 320.dp).verticalScroll(rememberScrollState()).padding(horizontal = Space.s16)) { UpdateNotices(outdated, accounts) }
    }
}

/** In place of a chat whose computer was removed from this phone, until another one is chosen from the list (iOS `RemovedComputerPage`). */
@Composable internal fun RemovedComputerPage(leading: (@Composable () -> Unit)?, bottomInset: Dp) = Box(Modifier.fillMaxSize().background(Palette.background)) {
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Box(Modifier.padding(start = Space.s16, top = Space.s6)) { leading?.invoke() }
        CallBarSlot(Modifier.padding(vertical = Space.s4))
        EmptyState("desktopcomputer.trianglebadge.exclamationmark", "This computer was removed", Modifier.fillMaxSize().padding(bottom = bottomInset))
    }
    TabRowGround(tabRowGap(), Modifier.align(Alignment.BottomCenter))
}

/** The Bots tab before there is a bot: what its computers wait for ([outdated]: those the list shows that need an update), or how to
 *  make the first one (iOS `NoChatPage`). Without the [leading] button the list stands beside it, and says so itself. */
@Composable internal fun NoChatPage(app: AccountContext, states: List<AppState>, shown: List<String>, outdated: List<AppState>, accounts: AccountStore,
    leading: (@Composable () -> Unit)?, create: NewChats, manage: () -> Unit, bottomInset: Dp) {
    if (LocalTabShown.current) AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Bots))
    val summary = connectionSummary(states)
    Box(Modifier.fillMaxSize()) {
        HeaderStage(bottomInset, { ListHeader(leading, tr("Bots"), TitleLine.Words(summary.filled(tr(summary.template)))) }) { room ->
            if (leading != null) Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room)) {
                UpdateNotices(outdated, accounts)
                if (outdated.isEmpty()) EmptyRoster(create.bot, states.waitsForBots(app.chats.firstOrNull(), shown), hasComputer = states.any { !app.isStale(it, states) }, showComputers = manage)
            }
        }
        TabRowGround(tabRowGap(), Modifier.align(Alignment.BottomCenter))
    }
}
