package com.codync.android

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import kotlinx.coroutines.flow.collectLatest

/** How late a scroll's frames came, in milliseconds a second (iOS `ScrollStutter`). */
enum class ScrollStutter(val wire: String) {
    Over10("over_10"), Over50("over_50");

    companion object {
        /** Null while there is too little scrolling to say, and for one that was smooth. */
        fun of(lateNanos: Long, scrolledNanos: Long): ScrollStutter? {
            if (scrolledNanos < 1_000_000_000) return null
            val rate = lateNanos * 1000 / scrolledNanos
            return when { rate < 10 -> null; rate < 50 -> Over10; else -> Over50 }
        }

        /** How late the frame [gap] after the last one came. A 60 Hz frame is on time whatever the screen can do: Android
         *  slows the screen down by itself. */
        fun late(gap: Long) = (gap - FRAME).takeIf { it > FRAME / 2 } ?: 0

        private const val FRAME = 1_000_000_000L / 60
    }
}

/** Watches [list] scroll under the reader's finger ([touched]), and reports once when its frames kept coming late. */
@Composable internal fun WatchScrollStutter(list: LazyListState, touched: () -> Boolean, working: Boolean) {
    val underWork by rememberUpdatedState(working)
    LaunchedEffect(list) {
        var late = 0L
        var scrolled = 0L
        var reported = false
        snapshotFlow { list.isScrollInProgress && touched() }.collectLatest { scrolling ->
            if (reported) return@collectLatest
            if (scrolling) {
                var last = withFrameNanos { it }
                while (true) withFrameNanos { now ->
                    late += ScrollStutter.late(now - last)
                    scrolled += now - last
                    last = now
                }
            }
            val stutter = ScrollStutter.of(late, scrolled) ?: return@collectLatest
            reported = true
            Analytics.capture(AnalyticsEvent.ChatScrollStuttered(stutter, underWork))
        }
    }
}
