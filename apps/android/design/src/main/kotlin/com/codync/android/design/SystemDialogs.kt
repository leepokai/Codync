package com.codync.android.design

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Text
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle

/*
 * The iPhone's system confirmation dialog and alert, drawn the way iOS draws them (measured on iOS 27), so both phones
 * ask the same way: a rounded card with the title in bold and the message in grey, both leading-aligned, and its answers
 * as full-width grey capsules, a destructive one in the system red.
 */

/**
 * A confirmation (delete, stop, sign out, a choice to make): iOS's action sheet, at the bottom of the screen. Like iOS it
 * has no Cancel button: a tap outside or Back closes it, and runs [onCancel] after [onDismiss].
 */
@Composable fun ConfirmationDialog(title: String, isPresented: Boolean, onDismiss: () -> Unit, message: String? = null,
    onCancel: (() -> Unit)? = null, actions: () -> List<DialogAction>) =
    DialogStage(title, isPresented, onDismiss, onCancel, Alignment.BottomCenter, cardWidth = 360.dp) {
        DialogText(title, message)
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            for (action in actions()) SystemDialogButton(action, Modifier.fillMaxWidth()) { if (isPresented) { onDismiss(); action.action() } }
        }
    }

/**
 * Something to read (an error, an explanation): iOS's alert, centered, with OK. With [actions] it offers them beside
 * Cancel instead (Cancel first in one row when there is one action, else last in a column).
 */
@Composable fun NoticeDialog(title: String, isPresented: Boolean, onDismiss: () -> Unit, message: String? = null,
    actions: () -> List<DialogAction> = { emptyList() }) =
    DialogStage(title, isPresented, onDismiss, onCancel = null, Alignment.Center, cardWidth = 320.dp) {
        DialogText(title, message)
        val shown = actions()
        val dismissButton = DialogAction(if (shown.isEmpty()) "OK" else "Cancel") {}
        val run = { action: DialogAction -> if (isPresented) { onDismiss(); action.action() } }
        if (shown.size == 1) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                for (action in listOf(dismissButton) + shown) SystemDialogButton(action, Modifier.weight(1f)) { run(action) }
            }
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                for (action in shown + dismissButton) SystemDialogButton(action, Modifier.fillMaxWidth()) { run(action) }
            }
        }
    }

/**
 * The stage every dialog shares: mounted while [isPresented] or fading out, over a dim that closes it, with Back closing
 * it too ([onCancel] after [onDismiss]); the card ([cardWidth] at most) sits at [alignment].
 */
@Composable private fun DialogStage(title: String, isPresented: Boolean, onDismiss: () -> Unit, onCancel: (() -> Unit)?,
    alignment: Alignment, cardWidth: Dp, content: @Composable () -> Unit) {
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
    // Still on screen while it fades out: a second cancel then runs nothing.
    val cancelNow = { if (isPresented) { dismiss(); cancelled?.invoke() } }
    BackHandler(isPresented) { cancelNow() }
    val bottom = alignment == Alignment.BottomCenter
    Overlay {
        Box(Modifier.fillMaxSize().graphicsLayer { alpha = shown.value }.background(Color.Black.copy(alpha = 0.2f))
            .clickable(remember { MutableInteractionSource() }, null) { cancelNow() }
            .navigationBarsPadding().imePadding().padding(horizontal = 20.dp, vertical = if (bottom) 12.dp else 24.dp), contentAlignment = alignment) {
            Column(Modifier.widthIn(max = cardWidth).fillMaxWidth()
                .graphicsLayer {
                    // iOS grows an alert in from a little larger, and a sheet from a little smaller.
                    val s = if (bottom) 0.92f + 0.08f * shown.value else 1.08f - 0.08f * shown.value
                    scaleX = s; scaleY = s; shadowElevation = 30f; shape = RoundedRectangle(34.dp); clip = true
                }
                .background(SystemDialogColors.card).clickable(remember { MutableInteractionSource() }, null) {}
                .semantics { paneTitle = spokenTitle }.padding(start = 16.dp, end = 16.dp, top = 24.dp, bottom = 16.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp)) {
                content()
            }
        }
    }
}

/** The title in bold over the message in grey, leading-aligned and inset to line up with the capsules' labels. */
@Composable private fun DialogText(title: String, message: String?) {
    Column(Modifier.padding(horizontal = 14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(tr(title), style = Type.title3.semibold, color = Palette.text)
        if (!message.isNullOrEmpty()) Text(tr(message), style = Type.subheadline, color = Palette.secondary)
    }
}

/** One answer: a grey capsule with its label centered, in the system red when destructive. */
@Composable private fun SystemDialogButton(action: DialogAction, modifier: Modifier, onClick: () -> Unit) {
    val (source, pressed) = rememberPress()
    Box(modifier.heightIn(min = 48.dp).clip(Capsule()).background(if (pressed) SystemDialogColors.pressed else SystemDialogColors.button)
        .graphicsLayer { alpha = if (action.enabled) 1f else 0.4f }
        .clickable(source, null, enabled = action.enabled, role = Role.Button, onClick = onClick).padding(horizontal = 16.dp, vertical = 12.dp),
        contentAlignment = Alignment.Center) {
        Text(if (action.verbatim) action.title else tr(action.title), style = Type.body,
            color = if (action.destructive) SystemDialogColors.destructive else Palette.text, textAlign = TextAlign.Center)
    }
}

/** iOS's own colors for its dialogs: the card's material, the capsules' grey and the system red. */
private object SystemDialogColors {
    val card: Color @Composable get() = if (LocalDark.current) Color(0xFF262628) else Color(0xFFF6F6F6)
    val button: Color @Composable get() = Palette.text.copy(alpha = if (LocalDark.current) 0.12f else 0.08f)
    val pressed: Color @Composable get() = Palette.text.copy(alpha = if (LocalDark.current) 0.2f else 0.14f)
    val destructive: Color @Composable get() = if (LocalDark.current) Color(0xFFFF453A) else Color(0xFFFF3B30)
}
