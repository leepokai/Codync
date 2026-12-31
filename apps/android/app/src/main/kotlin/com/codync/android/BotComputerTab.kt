package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import com.codync.android.core.Bot
import com.codync.android.core.BotDraft
import com.codync.android.core.LinkState
import com.codync.android.core.ScreenSize
import com.codync.android.core.ScreenViewport
import com.codync.android.core.computerUseImpossible
import com.codync.android.core.computerUseNote
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/**
 * The computer the bot lives on (iOS `BotComputerTab`): how it's connected, a view-only look at its screen once tapped (tap
 * the live picture to open the screen), whether the bot may use it and whether it has a browser of its own; then the other
 * computers it may work on.
 */
@Composable internal fun BotComputerTab(bot: Bot, state: AppState, store: AppStore, draft: BotDraft, online: Boolean, change: (BotDraft) -> Unit) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.BotComputer))
    Column(verticalArrangement = Arrangement.spacedBy(Space.s16)) {
        CardSection {
            row {
                Column(verticalArrangement = Arrangement.spacedBy(Space.s12)) {
                    ComputerHeader(state)
                    ScreenPreview(bot, state, store)
                }
            }
        }
        // Saved with the rest of the draft, so a save of the other settings never sends it back.
        state.screen?.let { screen ->
            CardSection {
                row {
                    SwitchRow("Use the computer", screen.computerUseNote(translator()), draft.computer, { change(draft.copy(computer = it)) },
                        enabled = online && (draft.computer || !screen.computerUseImpossible))
                }
            }
        }
        browserState(state.hello)?.let { browser ->
            CardSection { row { BrowserSwitch(browser, bot, store, online, draft.browser) { change(draft.copy(browser = it)) } } }
        }
        OtherComputersSection(bot, state, store)
    }
}

/** The computer's badge (as on its heading and in Computer management), its name, and its connection as the computer filter says it. */
@Composable private fun ComputerHeader(state: AppState) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        ComputerBadge(state.hello?.text("device"), 20.dp, state.computer.color)
        WordsRow(Modifier.weight(1f), gap = Space.s8, words = {
            Text(state.hostName, style = Type.body.medium, color = Palette.text, maxLines = 1)
        }) { Text(tr(connectionLabel(state)), style = Type.footnote, color = if (state.unreachable) Palette.warning else Palette.secondary) }
    }
}

/**
 * The computer's main display, live and view only, once tapped and while this tab shows with the app in front; it pauses
 * when nobody touches the app for a while. It lets go while the full viewer has the screen (one stream from this phone at a
 * time). Tapping the live picture opens that viewer: watching, when this bot is the one using the computer.
 */
@Composable private fun ScreenPreview(bot: Bot, state: AppState, store: AppStore) {
    val screen = state.screen
    val display = screen?.mainDisplay
    val inFront = LocalLifecycleOwner.current.lifecycle.currentStateAsState().value.isAtLeast(Lifecycle.State.STARTED)
    val available = state.connection is LinkState.Ready && screen?.available == true && display != null
    // Nothing streams until the picture is tapped; back from the background, it waits for a tap again.
    var prompt by remember { mutableStateOf<ScreenPrompt?>(ScreenPrompt.Start) }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { prompt = ScreenPrompt.Start }
    val watch = available && inFront && state.screenRequest == null && prompt == null
    var session by remember { mutableStateOf<ScreenSession?>(null) }
    DisposableEffect(watch, display?.id) {
        val next = display?.takeIf { watch }?.let { ScreenSession(store, it).also(ScreenSession::start) }
        session = next
        onDispose { next?.close(); session = null }
    }
    PauseWhenIdle(session, AnalyticsScreen.BotComputer) { prompt = ScreenPrompt.Paused }
    val live = session?.phase == ScreenSession.Phase.Live
    val agent = screen?.agentShown(state.bots)
    val label = tr("Open the screen")
    CompositionLocalProvider(LocalDark provides true) {
        BoxWithConstraints(Modifier.fillMaxWidth().aspectRatio(16f / 10f).clip(RoundedRectangle(Radius.m)).background(Palette.black)
            .then(if (live) Modifier.plainButton { store.openScreen(bot.id.takeIf { screen?.agentBot == bot.id }) }
                .semantics { contentDescription = label } else Modifier)) {
            val s = session
            when {
                s != null && display != null -> {
                    val view = ScreenSize(maxWidth.value.toDouble(), maxHeight.value.toDouble())
                    val fit = ScreenViewport(ScreenSize(display.width, display.height), view).let { it.frame(it.displayBounds) }
                    ScreenVideo(s, fit, Modifier.fillMaxSize())
                    // Pixels for the picture's size; the session sends them again once its channel opens.
                    val density = LocalDensity.current.density
                    LaunchedEffect(s, view) { s.view(null, ScreenSize(view.width * density, view.height * density)) }
                    SessionNotice(s, compact = true)
                }
                // Waiting for a tap (below); or the full viewer has the screen, or the app is in the background.
                available -> Unit
                else -> Unavailable(state, compact = true)
            }
            PlayNotice(prompt.takeIf { available }, compact = true) { prompt = null }
            AnimatedVisibility(live && agent != null, Modifier.align(Alignment.TopStart).padding(Space.s8),
                enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
                AgentAtScreen(agent.orEmpty())
            }
            AnimatedVisibility(live, Modifier.align(Alignment.BottomEnd).padding(Space.s8), enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
                Box(Modifier.size(28.dp).clip(CircleShape).background(Palette.shade), contentAlignment = Alignment.Center) {
                    Symbol("arrow.up.left.and.arrow.down.right", size = 14.dp, tint = Palette.white)
                }
            }
        }
    }
}
