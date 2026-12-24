package com.codync.android

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import com.codync.android.core.Bot
import com.codync.android.core.ReplyQuote
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/** The button the box over an artifact folds into: as tall as the box's corners are round, so opening only changes its size. */
private val FOLDED = Radius.xl * 2

/**
 * The message box over an artifact's page ([ArtifactMessage]): it names the artifact in place of the quote it sends with,
 * and folds into a button.
 */
internal class ArtifactBox(
    val title: String,
    /** What opened it; null while it folds. */
    val opened: ArtifactBoxToggle?,
    /** How far it has grown out of its button: 0 is the button, 1 the whole box. */
    val grown: () -> Float,
    /** Folds it, once the user asks or a message went out. */
    val fold: (ArtifactBoxToggle) -> Unit,
)

/**
 * Where the user writes about an artifact, over the end of its page: a glass button in the corner, so the page has the
 * screen to itself, which grows into the chat's message box and shrinks back once a message went out or the box is
 * folded. What was typed and attached stays in the store either way, under [draftKey]. A message quotes the artifact's
 * card ([quote]).
 */
@Composable internal fun ArtifactMessage(bot: Bot, quote: ReplyQuote, title: String, draftKey: String, state: AppState, store: AppStore) {
    fun drafted() = store.state.value.drafts[draftKey]?.let { it.text.isNotBlank() || it.files.isNotEmpty() } == true
    fun report(open: Boolean, by: ArtifactBoxToggle) = Analytics.capture(AnalyticsEvent.ArtifactBoxToggled(open, by, drafted()))
    // What opened the box; null while it is folded. A message left unsent here opens it with the artifact.
    var opened by remember(draftKey) { mutableStateOf(if (drafted()) ArtifactBoxToggle.Draft else null) }
    val grown = animateFloatAsState(if (opened != null) 1f else 0f, Motion.layout(), label = "Message box")
    val boxed by remember(draftKey) { derivedStateOf { opened != null || grown.value > 0f } }
    val focus = LocalFocusManager.current
    LaunchedEffect(draftKey) { if (opened == ArtifactBoxToggle.Draft) report(open = true, ArtifactBoxToggle.Draft) }
    CompositionLocalProvider(LocalGlassOverPage provides true) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.BottomEnd) {
            if (boxed) MessageComposer(bot, state, store, onCall = null, replyTo = quote, draftKey = draftKey,
                about = ArtifactBox(title, opened, { grown.value }) { by ->
                    if (opened != null) {
                        opened = null
                        focus.clearFocus()
                        report(open = false, by)
                    }
                })
            ArtifactMessageButton(title, bare = boxed, enabled = opened == null, Modifier.graphicsLayer { alpha = 1f - grown.value }) {
                opened = ArtifactBoxToggle.Button
                report(open = true, ArtifactBoxToggle.Button)
            }
        }
    }
}

/** The box's button, on glass of its own unless [bare]: over the box, which has the glass while it grows out of the button. */
@Composable private fun ArtifactMessageButton(title: String, bare: Boolean, enabled: Boolean, modifier: Modifier, open: () -> Unit) {
    val (source, pressed) = rememberPress()
    val label = messageAbout(title)
    Box(Modifier.padding(start = Space.s16, end = Space.s16, top = Space.s6, bottom = Space.s16).size(FOLDED)
        .then(if (bare) Modifier else Modifier.glass(RoundedRectangle(Radius.xl), pressed = pressed))
        .then(if (enabled) Modifier.clickable(source, null, role = Role.Button, onClick = open).semantics { contentDescription = label } else Modifier)
        .then(modifier), contentAlignment = Alignment.Center) {
        Symbol("text.bubble", size = 22.dp, tint = Palette.text)
    }
}

/** What the box over an artifact titled [title] and its button are called. */
@Composable internal fun messageAbout(title: String): String = tr("Message about “{title}”").replace("{title}", title)

/**
 * A message box's glass. Over an artifact ([about]) it grows out of the button at its bottom end: the box inside is laid
 * out whole all along, so nothing in it wraps anew, and is let out from that corner. It keeps touches off the page behind it.
 */
@Composable internal fun Modifier.boxGlass(about: ArtifactBox?): Modifier {
    val shape = RoundedRectangle(Radius.xl)
    if (about == null) return glass(shape)
    return wrapContentWidth(Alignment.End).glass(shape).clip(shape).pointerInput(Unit) {}.layout { measurable, constraints ->
        val box = measurable.measure(constraints.copy(minWidth = constraints.maxWidth))
        val grown = about.grown()
        val button = FOLDED.roundToPx()
        val (width, height) = lerp(button, box.width, grown) to lerp(button, box.height, grown)
        layout(width, height) { box.placeRelativeWithLayer(width - box.width, height - box.height) { alpha = grown } }
    }
}
