package com.codync.android

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.LinkState
import com.codync.android.core.artifactDraftKey
import com.codync.android.core.artifactQuote
import com.codync.android.design.*
import kotlin.math.roundToInt

/**
 * The artifact a viewer shows, with what's known before its details arrive: a title, and the card to reply to. `botId`: the
 * bot that owns it, not always the chat's (a group member's Library, from the group).
 */
internal data class OpenArtifact(val botId: String, val id: String, val title: String, val entryId: String?)

/**
 * `content` over everything while `open` is set, sliding up like a full-screen cover; it keeps its artifact while it slides
 * away. The caller's `content` brings the state, so the layer follows it as a sheet's content does.
 */
@Composable internal fun ArtifactLayer(open: OpenArtifact?, content: @Composable (OpenArtifact) -> Unit) {
    val visible = remember { MutableTransitionState(false) }
    visible.targetState = open != null
    val last = lastOf(open)
    if (!visible.currentState && !visible.targetState) return
    Overlay {
        AnimatedVisibility(visible, enter = slideInVertically(Motion.layoutOffset) { it } + fadeIn(Motion.fade()),
            exit = slideOutVertically(Motion.layoutOffset) { it } + fadeOut(Motion.fade())) {
            last?.let { content(it) }
        }
    }
}

/**
 * An artifact full size (docs/features/artifacts/viewer.md), its page over the whole screen: close, its title (tap to
 * rename) and share on top, a message about it in the bottom corner ([ArtifactMessage]). It reads the artifact again when
 * the bot publishes a newer version.
 */
@Composable internal fun ArtifactViewer(open: OpenArtifact, bot: Bot, state: AppState, store: AppStore, close: () -> Unit) {
    val artifacts = state.artifacts
    val artifact = artifacts.details[open.id]
    val title = artifact?.title ?: open.title
    val newest = artifacts.newest(open.id)
    val online = state.actualConnection is LinkState.Ready
    LaunchedEffect(open.id, newest, online) { store.loadArtifact(bot.id, open.id) }
    var naming by remember { mutableStateOf<Naming?>(null) }
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Artifact))
    // The artifact crashed its renderer: this view is done; opening the artifact again starts a new one.
    var gone by remember(open.id) { mutableStateOf(false) }
    BackHandler(onBack = close)
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    val headerBottom = top + SCREEN_HEADER_HEIGHT
    // The page's end that the message box, its button or the navigation bar covers, once laid out.
    var covered by remember { mutableStateOf<Int?>(null) }
    val density = LocalDensity.current
    // As the chat: the artifact runs under the status bar and the header, blurring away there (`ScrollEdge`), and its page
    // starts below them. It runs on to the screen's bottom too, behind the message box and the navigation bar.
    GlassStage(Modifier.fillMaxSize().background(Palette.background)
        .windowInsetsPadding(WindowInsets.navigationBars.only(WindowInsetsSides.Horizontal)).imePadding(), chrome = {
        CompositionLocalProvider(LocalGlassOverPage provides true) {
            // Whole down to the title's end, so that no part of the title lies where it fades.
            ScrollEdge(Edge.Top, headerBottom + 24.dp, solid = 0.7f)
            // The iPhone's sheet bar: Close and share as glass buttons at the corners, the title (tap to rename) between them.
            Box(Modifier.padding(top = top)) {
                FloatingScreenHeader({ HeaderButton("xmark", "Close artifact", action = close) }, {
                    Text(title, Modifier.padding(horizontal = HEADER_BUTTON + Space.s12).plainButton {
                        naming = Naming("Rename artifact", title) { store.renameArtifact(bot.id, open.id, it) }
                    }, style = Type.body.semibold,
                        color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }) { HeaderButton("square.and.arrow.up", "Share artifact") { store.shareArtifact(bot.id, open.id, title) } }
            }
            Box(Modifier.align(Alignment.BottomCenter).onSizeChanged { covered = with(density) { it.height.toDp() }.value.roundToInt() }.navigationBarsPadding()) {
                // No card (a workflow step published it): nothing a message could reply to. A card in another chat of the
                // bot's (its own, or a group's) still takes a message from this one (`chat::replies`).
                val quote = (artifact?.entryId ?: open.entryId)?.let { artifactQuote(it, bot.id, open.id, title) }
                if (quote != null) ArtifactMessage(bot, quote, title, artifactDraftKey(bot.id, open.id), state, store)
            }
        }
    }) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            val html = artifacts.html[open.id]?.text
            val failure = artifacts.failures[open.id]
            when {
                gone -> ArtifactFailure(null)
                // A newer version that couldn't be read leaves the one shown.
                html != null -> ArtifactWebView(open.id, html, gone = { gone = true }, Modifier.fillMaxSize()) {
                    covered?.let { PageCover(headerBottom.value.toInt(), it) }
                }
                failure != null -> ArtifactFailure(failure)
                else -> Spinner(20.dp)
            }
        }
    }
    NameDialog(naming, "Artifact title", { naming = null })
}

@Composable private fun ArtifactFailure(detail: String?) {
    Column(Modifier.padding(Space.s32), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s6)) {
        Text(tr("Couldn't open the artifact"), style = Type.headline, color = Palette.text, textAlign = TextAlign.Center)
        if (detail != null) Text(tr(detail), style = Type.subheadline, color = Palette.secondary, textAlign = TextAlign.Center)
    }
}
