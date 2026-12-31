package com.codync.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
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
        if (state != null) chat(state.copy(selectedBot = page.botId), if (at == 0) own else ChatOnTabs({ GlassBackButton(back) }, under = under))
    }
}

/**
 * The Bots tab's chats that can show. With none of its own, or once its bot is gone, it goes on with the first of the bots the drawer lists
 * ([listed], of the [shown] computers): here at once, in the account from then on (iOS `RootView`).
 */
@Composable internal fun botsTabChats(app: AccountContext, accounts: AccountStore, states: List<AppState>, listed: List<AppState>, shown: List<String>): List<ShownChat> {
    val own = app.chats.firstOrNull()
    val first = if (own == null || states.isGone(own)) listed.firstBot(shown) else null
    val gone = app.chats.any(states::isGone)
    LaunchedEffect(first, gone) { if (first != null || gone) accounts.leaveGone(first) }
    return (listOfNotNull(first ?: own) + app.chats.drop(1)).filter { states.bot(it) != null }
}

/** The Bots tab before there is a bot: what its computers wait for, or how to make the first one (iOS `NoChatPage`). */
@Composable internal fun NoChatPage(app: AccountContext, states: List<AppState>, accounts: AccountStore, leading: (@Composable () -> Unit)?, create: NewChats,
    manage: () -> Unit, bottomInset: Dp) {
    if (LocalTabShown.current) AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Bots))
    val summary = connectionSummary(states)
    val outdated = states.filter { it.mismatch != null }
    Box(Modifier.fillMaxSize()) {
        HeaderStage(bottomInset, { ListHeader(leading, tr("Bots"), TitleLine.Words(summary.filled(tr(summary.template)))) }) { room ->
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room)) {
                if (outdated.isEmpty()) EmptyRoster(create.bot, states.waitsForBots(app.chats.firstOrNull()), hasComputer = states.any { !app.isStale(it, states) }, showComputers = manage)
                else for (state in outdated) key(state.computer.id) {
                    val store = accounts.store(state.computer.id)
                    val mismatch = state.mismatch
                    if (store != null && mismatch != null) UpdateNeededCard(state, mismatch, store::requestHostUpdate, Modifier.padding(vertical = Space.s8))
                }
            }
        }
        TabRowGround(tabRowGap(), Modifier.align(Alignment.BottomCenter))
    }
}
