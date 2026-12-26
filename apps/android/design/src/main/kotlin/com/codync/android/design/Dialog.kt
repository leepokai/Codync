package com.codync.android.design

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle

/**
 * A button in a dialog (a confirmation, a notice or a text prompt); [enabled] is off while what it asks for isn't valid
 * yet (a field that doesn't read). [verbatim] shows [title] as it is, never translated: words the user or a bot gave.
 */
class DialogAction(val title: String, val destructive: Boolean = false, val enabled: Boolean = true, val verbatim: Boolean = false, val action: () -> Unit)

/**
 * Something to type (a name, a size): a centered card over a dimmed screen with the [field], the actions and Cancel.
 * Confirmations and notices are iOS's system dialogs ([ConfirmationDialog], [NoticeDialog] in SystemDialogs.kt); this
 * card is for the text field only, as on iOS. [onCancel] runs when it closes without an action (Cancel, Back, or a tap
 * on the dim), after [onDismiss].
 */
@Composable fun TextPrompt(title: String, isPresented: Boolean, onDismiss: () -> Unit, message: String? = null,
    field: @Composable () -> Unit, onCancel: (() -> Unit)? = null, actions: () -> List<DialogAction>) {
    val shown = remember { Animatable(0f) }
    var mounted by remember { mutableStateOf(isPresented) }
    val focus = LocalFocusManager.current
    LaunchedEffect(isPresented) {
        if (isPresented) { mounted = true; focus.clearFocus(); shown.animateTo(1f, Motion.layout()) }
        else { shown.animateTo(0f, Motion.fade()); mounted = false }
    }
    if (!mounted) return
    val spokenTitle = tr(title)
    val dismiss by rememberUpdatedState(onDismiss)
    val cancelled by rememberUpdatedState(onCancel)
    // Still on screen while it fades out: a second Cancel then runs nothing.
    val cancelNow = { if (isPresented) { dismiss(); cancelled?.invoke() } }
    BackHandler(isPresented) { cancelNow() }
    Overlay {
        Box(Modifier.fillMaxSize().graphicsLayer { alpha = shown.value }) {
            ModalDim(Palette.scrim) { cancelNow() }
            Box(Modifier.fillMaxSize().imePadding().padding(Space.s24), contentAlignment = Alignment.Center) {
                Column(Modifier.widthIn(max = 320.dp).fillMaxWidth()
                    .graphicsLayer { val s = 0.96f + 0.04f * shown.value; scaleX = s; scaleY = s; shadowElevation = 24f; shape = RoundedRectangle(Radius.xl); clip = true }
                    .background(Palette.bubbleAgent).keepsTaps()
                    .semantics { paneTitle = spokenTitle }.verticalScroll(rememberScrollState()).padding(Space.s20),
                    verticalArrangement = Arrangement.spacedBy(Space.s14), horizontalAlignment = Alignment.CenterHorizontally) {
                    Column(verticalArrangement = Arrangement.spacedBy(Space.s6), horizontalAlignment = Alignment.CenterHorizontally) {
                        Text(tr(title), style = Type.headline, color = Palette.text, textAlign = TextAlign.Center)
                        if (!message.isNullOrEmpty()) Text(tr(message), style = Type.subheadline, color = Palette.secondary, textAlign = TextAlign.Center)
                    }
                    field()
                    DialogButtons(cancelFirst = true) {
                        DialogButton(tr("Cancel"), destructive = false, prominent = false) { cancelNow() }
                        for (action in actions()) DialogButton(if (action.verbatim) action.title else tr(action.title), action.destructive, prominent = true, enabled = action.enabled) {
                            // Still on screen while it fades out: a tap then (after Cancel or Back) runs nothing.
                            if (isPresented) { dismiss(); action.action() }
                        }
                    }
                }
            }
        }
    }
}

/**
 * A dialog's answers in one row, Cancel first ([DialogRow.widths]); only when the labels don't fit side by side do
 * they stack full width, the actions on top and Cancel ([cancelFirst], the first child) last.
 */
@Composable private fun DialogButtons(cancelFirst: Boolean, content: @Composable () -> Unit) =
    Layout(content, Modifier.fillMaxWidth()) { measurables, constraints ->
        val gap = Space.s8.roundToPx()
        val width = constraints.maxWidth
        val widths = DialogRow.widths(measurables.map { it.maxIntrinsicWidth(Constraints.Infinity) }, width, gap)
        if (widths != null) {
            val placeables = measurables.zip(widths) { measurable, share -> measurable.measure(Constraints.fixedWidth(share)) }
            layout(width, placeables.maxOfOrNull { it.height } ?: 0) {
                var x = 0
                for (placeable in placeables) { placeable.placeRelative(x, 0); x += placeable.width + gap }
            }
        } else {
            val placeables = DialogRow.stackOrder(measurables.size, cancelFirst).map { measurables[it].measure(Constraints.fixedWidth(width)) }
            layout(width, placeables.sumOf { it.height } + gap * (placeables.size - 1).coerceAtLeast(0)) {
                var y = 0
                for (placeable in placeables) { placeable.place(0, y); y += placeable.height + gap }
            }
        }
    }

/** Where a dialog's answers go, apart from Compose so it can be tested. */
internal object DialogRow {
    /**
     * Each button's width in one row of [width]: equal shares when every label ([natural] widths) fits one, else each
     * label's own width plus an equal part of what's left; null when they don't fit side by side.
     */
    fun widths(natural: List<Int>, width: Int, gap: Int): List<Int>? {
        if (natural.isEmpty()) return null
        val room = width - gap * (natural.size - 1)
        val share = room / natural.size
        if (natural.all { it <= share }) return List(natural.size) { share }
        val left = room - natural.sum()
        return if (left >= 0) natural.map { it + left / natural.size } else null
    }

    /** The order the buttons stack in: Cancel (the first, when there is one) moves to the bottom. */
    fun stackOrder(count: Int, cancelFirst: Boolean): List<Int> =
        if (cancelFirst && count > 0) (1 until count) + 0 else (0 until count).toList()
}

@Composable private fun DialogButton(title: String, destructive: Boolean, prominent: Boolean, enabled: Boolean = true, action: () -> Unit) {
    val (source, pressed) = rememberPress()
    Box(Modifier.fillMaxWidth().pressScale(pressed).graphicsLayer { alpha = if (enabled) (if (pressed) 0.85f else 1f) else 0.4f }.clip(Capsule())
        .background(if (destructive) Palette.dangerFill else if (prominent) Palette.accentFill else Palette.bubbleUser)
        .clickable(source, null, enabled = enabled, role = Role.Button, onClick = action).padding(horizontal = Space.s14, vertical = Space.s12), contentAlignment = Alignment.Center) {
        Text(title, style = Type.body.medium, color = if (destructive) Palette.onDanger else if (prominent) Palette.onAccent else Palette.text)
    }
}
