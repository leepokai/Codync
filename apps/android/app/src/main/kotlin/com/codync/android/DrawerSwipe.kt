package com.codync.android

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.systemGestures
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.LayoutDirection
import com.codync.android.design.SwipeKeeper
import kotlin.math.abs

/**
 * The swipe that moves the page (iOS `DrawerSwipe`): to the right where it [opens] the drawer, unless what is under the finger keeps it
 * ([keeper]), and either way once some of the drawer shows. It hears the finger before anything on the page does, so what
 * scrolls or was pressed there lets go as the page moves. The screen's edges are the system's own, whose swipe goes back.
 */
@Composable internal fun Modifier.movedBySwipes(drawer: Drawer, keeper: SwipeKeeper, opens: Boolean): Modifier {
    val focus = LocalFocusManager.current
    val system = WindowInsets.systemGestures
    val opening by rememberUpdatedState(opens)
    return pointerInput(drawer, keeper) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            keeper.keeps = false
            val free = system.getLeft(this, LayoutDirection.Ltr)..size.width - system.getRight(this, LayoutDirection.Ltr)
            if (down.position.x.toInt() !in free) return@awaitEachGesture
            val speed = VelocityTracker().apply { addPointerInputChange(down) }
            val start = awaitAcross(down, speed) ?: return@awaitEachGesture
            if (!drawer.isShown && (!opening || keeper.keeps || start.position.x < down.position.x)) return@awaitEachGesture
            focus.clearFocus()
            drawer.grab()
            follow(start, speed, drawer)
        }
    }
}

/** The finger once it is clearly swiping across, by more than it goes up or down; null for a tap, a scroll or a hold, which lifts what is there. */
private suspend fun AwaitPointerEventScope.awaitAcross(down: PointerInputChange, speed: VelocityTracker): PointerInputChange? {
    while (true) {
        val finger = next(down.id, speed)
        if (finger == null || !finger.pressed || finger.uptimeMillis - down.uptimeMillis >= viewConfiguration.longPressTimeoutMillis) return null
        val moved = finger.position - down.position
        if (moved.getDistance() > viewConfiguration.touchSlop) return finger.takeIf { abs(moved.x) > abs(moved.y) * 1.15f }
    }
}

/** Takes the page along from [start] until the finger leaves it, thrown; one the system took for a gesture of its own throws nothing. */
private suspend fun AwaitPointerEventScope.follow(start: PointerInputChange, speed: VelocityTracker, drawer: Drawer) {
    var finger: PointerInputChange? = start
    try {
        while (finger?.pressed == true) {
            drawer.drag(finger.position.x - start.position.x)
            finger.consume()
            finger = next(start.id, speed)
        }
    } finally {
        drawer.release(if (finger == null || finger.isConsumed) 0f else speed.calculateVelocity().x)
    }
}

/** Where the finger [id] is next, which [speed] takes note of; null when it is gone. */
private suspend fun AwaitPointerEventScope.next(id: PointerId, speed: VelocityTracker): PointerInputChange? =
    awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == id }?.also { speed.addPointerInputChange(it) }
