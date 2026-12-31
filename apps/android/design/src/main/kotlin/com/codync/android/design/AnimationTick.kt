package com.codync.android.design

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.delay

/** What moves by itself rests in here (iOS `standsStill`): a list that lies out of sight under a page. */
val LocalStandsStill = compositionLocalOf { false }

/**
 * The clock of what moves for as long as a bot works (its avatar, its orb), in nanoseconds: 30 steps a second, whatever the
 * screen can do. Every step draws the page again with the glass over it, so all that moves steps in the same frame.
 * Stands still while not [running], where [LocalStandsStill] says so and while the app isn't in front. Read it where it is drawn, not in composition.
 */
@Composable fun rememberAnimationTick(running: Boolean): State<Long> {
    val tick = remember { mutableLongStateOf(0L) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    if (running && !LocalStandsStill.current) LaunchedEffect(lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) {
                val now = withFrameNanos { it }
                tick.longValue = now
                delay(AnimationTick.wait(now))
            }
        }
    }
    return tick
}

internal object AnimationTick {
    private const val STEP = 1_000_000_000L / 30
    /** Awake this long before a step, so the next frame asked for is the step's own on any screen. */
    private const val EARLY = 4_000_000L

    /** Milliseconds from the frame at [now] until just before the next step: steps fall on the same moments for everyone. */
    fun wait(now: Long): Long {
        val step = (now + EARLY) / STEP + 1
        return ((step * STEP - EARLY - now) / 1_000_000L).coerceAtLeast(1)
    }
}
