package com.codync.android.design

import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsTopHeight
import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.node.Ref
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import com.kyant.shapes.Capsule
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/** Closes the modal the content is in (`\.dismissModal`). */
val LocalDismissModal = staticCompositionLocalOf<() -> Unit> { {} }

/**
 * The iOS sheet at its large detent: slides up over a dimmed app, a grabber on top, and
 * drags down to close (also from content scrolled to its top; the first drag while something is
 * typed only puts the keyboard away). The keyboard of the page under it goes as it opens, as iOS
 * puts it away. Content titles itself with `ModalHeader` and closes with `LocalDismissModal`.
 */
@Composable fun CodyncSheet(isPresented: Boolean, onDismiss: () -> Unit, fitted: Boolean = false, content: @Composable () -> Unit) {
    val shown = remember { Animatable(0f) }
    var mounted by remember { mutableStateOf(isPresented) }
    val focus = LocalFocusManager.current
    LaunchedEffect(isPresented) {
        if (isPresented) {
            mounted = true
            focus.clearFocus()
            shown.animateTo(1f, Motion.present())
        } else {
            shown.animateTo(0f, Motion.present())
            mounted = false
        }
    }
    if (!mounted) return
    val dismiss by rememberUpdatedState(onDismiss)
    OverlayCloses(isPresented) { dismiss() }
    Overlay { SheetFrame(shown.value, fitted, { dismiss() }, content) }
}

/** `.codyncSheet(item:)`: keeps showing the last item while the sheet slides away. */
@Composable fun <T : Any> CodyncSheet(item: T?, onDismiss: () -> Unit, content: @Composable (T) -> Unit) {
    val last = lastOf(item)
    CodyncSheet(item != null, onDismiss) { last?.let { content(it) } }
}

/** [item] while it's set, else the last one: what a sheet, dialog or page shows keeps its words while it goes away. */
@Composable fun <T : Any> lastOf(item: T?): T? {
    // Not a state: an object made anew each time, which equals no other, would have the page composed again forever.
    val last = remember { Ref<T>() }
    if (item != null) last.value = item
    return last.value
}

@Composable private fun SheetFrame(shown: Float, fitted: Boolean, dismiss: () -> Unit, content: @Composable () -> Unit) {
    val dark = LocalDark.current
    val scope = rememberCoroutineScope()
    val drag = remember { Animatable(0f) }
    val keyboard = LocalKeyboardKeeper.current
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val height = with(LocalDensity.current) { maxHeight.toPx() }
        val closeAt = height * 0.25f
        fun release(velocity: Float) {
            if (keyboard.holdsSheet) return
            scope.launch {
                if (drag.value > closeAt || velocity > 1600f) dismiss() else drag.animateTo(0f, Motion.layout())
            }
        }
        val pull = remember {
            object : NestedScrollConnection {
                override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                    if (drag.value <= 0f || available.y >= 0f) return Offset.Zero
                    val used = maxOf(available.y, -drag.value)
                    scope.launch { drag.snapTo(drag.value + used) }
                    return Offset(0f, used)
                }

                override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                    if (available.y <= 0f || source != NestedScrollSource.UserInput || keyboard.holdsSheet) return Offset.Zero
                    scope.launch { drag.snapTo(drag.value + available.y) }
                    return Offset(0f, available.y)
                }

                override suspend fun onPreFling(available: Velocity): Velocity {
                    if (drag.value <= 0f) return Velocity.Zero
                    release(available.y)
                    return available
                }
            }
        }
        ModalDim(SystemColors.sheetDim.let { it.copy(alpha = it.alpha * shown) }, dismiss)
        val offset = (1f - shown) * height + drag.value
        Column(Modifier.fillMaxSize(), verticalArrangement = if (fitted) Arrangement.Bottom else Arrangement.Top) {
            if (!fitted) {
                Spacer(Modifier.windowInsetsTopHeight(WindowInsets.statusBars))
                Spacer(Modifier.height(Space.s10))
            }
            Box(Modifier.fillMaxWidth()
                .then(if (fitted) Modifier else Modifier.fillMaxSize())
                .offset { IntOffset(0, offset.roundToInt()) }
                .graphicsLayer { shadowElevation = if (dark) 0f else 24f; shape = SystemShapes.sheet; clip = true }
                .background(Palette.background)
                .keepsTaps()
                .draggable(rememberDraggableState { delta -> if (!keyboard.holdsSheet) scope.launch { drag.snapTo((drag.value + delta).coerceAtLeast(0f)) } },
                    Orientation.Vertical, onDragStopped = { velocity -> release(velocity) })
                .nestedScroll(pull)) {
                CompositionLocalProvider(LocalDismissModal provides dismiss) {
                    if (fitted) Column(Modifier.fillMaxWidth().navigationBarsPadding().imePadding()) { content() }
                    else GlassStage(Modifier.fillMaxSize().navigationBarsPadding().imePadding()) { content() }
                }
                Box(Modifier.fillMaxWidth().padding(top = Space.s4), contentAlignment = Alignment.TopCenter) {
                    Box(Modifier.size(36.dp, 5.dp).clip(Capsule()).background(SystemColors.grabber))
                }
            }
        }
    }
}
