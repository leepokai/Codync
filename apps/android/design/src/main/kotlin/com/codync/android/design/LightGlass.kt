package com.codync.android.design

import android.app.ActivityManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Handler
import android.os.HandlerThread
import android.os.PowerManager
import android.view.FrameMetrics
import android.view.Window
import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.ContextCompat
import androidx.core.content.edit

/** Why glass is light: a nearly solid surface that doesn't blur what lies behind it (iOS `LightGlass`). */
enum class LightGlassReason(val wire: String) {
    BatterySaver("battery_saver"), LowMemory("low_memory"), SlowDrawing("slow_drawing")
}

/** Whether glass and scroll edges are light: see [LightGlassWhenNeeded]. */
val LocalLightGlass = staticCompositionLocalOf { false }

/**
 * Glass blurs what lies behind it again for every frame drawn, which a weak GPU can't keep up with and which costs battery
 * (#347). It turns light by itself, with no setting: in battery saver, on a phone Android calls low on memory, and once
 * drawing has proved slow here (kept until the app is updated to another [version]). [onLight] hears each reason once, and
 * [onStillSlow] that drawing is slow with light glass too.
 */
@Composable fun LightGlassWhenNeeded(version: Int, onLight: (LightGlassReason) -> Unit, onStillSlow: () -> Unit,
    content: @Composable () -> Unit) {
    val context = LocalContext.current
    val saver = batterySaver(context)
    val lowMemory = remember(context) { context.getSystemService(ActivityManager::class.java).isLowRamDevice }
    val kept = remember(context) { context.getSharedPreferences("codync-glass", Context.MODE_PRIVATE) }
    var slow by remember { mutableStateOf(kept.getInt(SLOW_IN, 0) == version) }
    val reason = when {
        slow -> LightGlassReason.SlowDrawing
        lowMemory -> LightGlassReason.LowMemory
        saver -> LightGlassReason.BatterySaver
        else -> null
    }
    val heard = remember { mutableSetOf<LightGlassReason>() }
    val tell by rememberUpdatedState(onLight)
    LaunchedEffect(reason) { if (reason != null && heard.add(reason)) tell(reason) }
    WatchSlowDrawing(light = reason != null) { light ->
        if (light) onStillSlow() else { slow = true; kept.edit { putInt(SLOW_IN, version) } }
    }
    CompositionLocalProvider(LocalLightGlass provides (reason != null), content = content)
}

private const val SLOW_IN = "slow_in_version"

@Composable private fun batterySaver(context: Context): Boolean {
    val power = remember(context) { context.getSystemService(PowerManager::class.java) }
    var on by remember(power) { mutableStateOf(power.isPowerSaveMode) }
    DisposableEffect(power) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) { on = power.isPowerSaveMode }
        }
        ContextCompat.registerReceiver(context, receiver, IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED),
            ContextCompat.RECEIVER_NOT_EXPORTED)
        on = power.isPowerSaveMode
        onDispose { context.unregisterReceiver(receiver) }
    }
    return on
}

/** Calls [onSlow] once when the window's frames keep taking too long to draw, and once more should they with [light] glass. */
@Composable private fun WatchSlowDrawing(light: Boolean, onSlow: (light: Boolean) -> Unit) {
    val activity = LocalActivity.current ?: return
    val tell by rememberUpdatedState(onSlow)
    DisposableEffect(activity.window, light) {
        val frames = SlowDrawing()
        val thread = HandlerThread("codync-frame-times").apply { start() }
        val listener = Window.OnFrameMetricsAvailableListener { window, metrics, _ ->
            if (frames.add(metrics.drawing())) window.decorView.post { tell(light) }
        }
        activity.window.addOnFrameMetricsAvailableListener(listener, Handler(thread.looper))
        onDispose { activity.window.removeOnFrameMetricsAvailableListener(listener); thread.quitSafely() }
    }
}

/** What the render thread and the GPU took: the frame without the app's own work on the main thread. */
private fun FrameMetrics.drawing(): Long = getMetric(FrameMetrics.TOTAL_DURATION) - MAIN_THREAD.sumOf { getMetric(it) }

private val MAIN_THREAD = listOf(FrameMetrics.UNKNOWN_DELAY_DURATION, FrameMetrics.INPUT_HANDLING_DURATION,
    FrameMetrics.ANIMATION_DURATION, FrameMetrics.LAYOUT_MEASURE_DURATION, FrameMetrics.DRAW_DURATION)

/** Tells once when over half the frames of a stretch took longer to draw than a 60 Hz screen gives them, with room to spare. */
internal class SlowDrawing {
    private var frames = 0
    private var late = 0
    private var spent = 0L
    private var told = false

    /** Whether the frame that took [nanos] settles that drawing is slow. */
    fun add(nanos: Long): Boolean {
        if (told) return false
        frames++
        spent += nanos
        if (nanos > LIMIT) late++
        if (frames < FRAMES || spent < STRETCH) return false
        told = late * 2 > frames
        frames = 0; late = 0; spent = 0
        return told
    }

    companion object {
        /** One and a half 60 Hz frames: a phone that slows its GPU down to save power still stays under it. */
        const val LIMIT = 25_000_000L
        /** This long spent on drawing, over at least [FRAMES]: a first screen's shaders and a phone busy for a moment don't decide it. */
        const val STRETCH = 6_000_000_000L
        const val FRAMES = 30
    }
}
