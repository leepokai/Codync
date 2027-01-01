package com.codync.android

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.text.style.TextOverflow
import com.kyant.shapes.Capsule
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin
import androidx.core.content.ContextCompat
import com.codync.android.core.*
import com.codync.android.design.*

/** Starts a call with `botId`, over any other, asking for the microphone first; `denied` reports a refusal. */
@Composable internal fun rememberStartVoice(botId: String, state: AppState, store: AppStore, denied: () -> Unit): () -> Unit {
    val context = LocalContext.current
    val accounts = LocalAccounts.current
    fun start(botId: String, generation: Int) = store.startVoice(botId, accounts?.stores?.value ?: listOf(store), generation)
    var requested by remember { mutableStateOf<Pair<String, Int>?>(null) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val owner = requested; requested = null
        if (owner != null && store.state.value.generation == owner.second && store.state.value.selectedBot == owner.first) {
            if (granted) start(owner.first, owner.second) else denied()
        }
    }
    return {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) start(botId, state.generation)
        else { requested = botId to state.generation; permission.launch(Manifest.permission.RECORD_AUDIO) }
    }
}

/** Opens this app's settings, where the microphone can be allowed. */
internal fun openAppSettings(context: android.content.Context) =
    context.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${context.packageName}")))

/**
 * A voice call as a floating glass bar with the bot, what is heard and said, the call settings, mute and the way out (iOS `CallBar`).
 * [openChat] goes to the bot's chat; null there.
 */
@Composable internal fun CallBar(call: OngoingCall, openChat: (() -> Unit)?) {
    val (view, state, store) = call
    val voice = view.state
    val bot = state.bots.firstOrNull { it.id == view.botId }
    var settings by remember { mutableStateOf(false) }
    val speaking = call.isSpeaking
    val status = tr(statusText(voice, bot?.status == "working"))
    val face = if (speaking) tr("Interrupt") else bot?.name.orEmpty()
    val hangUp = tr("End call")
    Column(Modifier.padding(horizontal = 12.dp).animateContentSize(Motion.layoutSize), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth().glass(Capsule()).padding(start = 14.dp, end = 7.dp, top = 7.dp, bottom = 7.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            // The bot; tapping it while it talks cuts the reply short, else it goes to its chat.
            val pulse = if (speaking && !LocalStandsStill.current) rememberInfiniteTransition(label = "Speaking").animateFloat(1f, 1.1f,
                infiniteRepeatable(tween(600), RepeatMode.Reverse), label = "Pulse") else null
            Box(Modifier.graphicsLayer { val s = pulse?.value ?: 1f; scaleX = s; scaleY = s }
                .plainButton(enabled = speaking || openChat != null) { if (speaking) store.interruptVoice() else openChat?.invoke() }
                .semantics { contentDescription = face; testTagsAsResourceId = true }.testTag("call-bot")) {
                if (bot != null) BotAvatar(bot, state.bots, 34.dp)
            }
            LevelDots(voice.level, speaking, bot?.status == "working", voice.phase.connecting,
                Modifier.weight(1f).height(20.dp).semantics { contentDescription = status })
            // Audio leaves the phone: say where.
            voice.provider?.let { provider ->
                val label = fill(tr("Voice by {name}"), "name" to provider.title)
                Text(provider.title, Modifier.semantics { contentDescription = label },
                    style = Type.caption2.semibold, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            RoundButton("Call settings", "gearshape") { settings = true }
            RoundButton(if (voice.muted) "Unmute" else "Mute", if (voice.muted) "mic.slash" else "mic", on = voice.muted, action = store::muteVoice)
            Box(Modifier.size(46.dp).clip(Capsule()).background(Palette.dangerFill).plainButton { store.endVoice() }
                .semantics { contentDescription = hangUp }, contentAlignment = Alignment.Center) {
                Symbol("xmark", size = 18.dp, tint = Palette.onDanger)
            }
        }
        voice.searchResult?.let { CallSearchView(it) }
        val failure = voice.error ?: if (voice.phase == VoicePhase.Failed) "Couldn't start voice audio. Check the microphone and installed voices." else null
        when {
            failure != null -> CallLine(failure, Palette.danger)
            voice.phase == VoicePhase.Interrupted -> CallLine("Audio paused by another app. Tap to resume.", Palette.secondary, store::resumeVoice)
            view.notice != null -> CallLine(view.notice, Palette.secondary)
        }
    }
    CodyncSheet(settings, { settings = false }) { VoiceChatSettings(state, store) }
}

@Composable private fun CallLine(text: String, color: Color, action: (() -> Unit)? = null) {
    Text(tr(text), Modifier.glass(Capsule()).then(if (action != null) Modifier.plainButton(action = action) else Modifier)
        .padding(horizontal = 12.dp, vertical = 8.dp), style = Type.footnote, color = color, textAlign = TextAlign.Center)
}

@Composable private fun RoundButton(label: String, systemImage: String, on: Boolean = false, action: () -> Unit) {
    val said = tr(label)
    Box(Modifier.size(46.dp).clip(Capsule()).background(if (on) Palette.accentFill else Palette.background).plainButton(action = action)
        .semantics { contentDescription = said }, contentAlignment = Alignment.Center) {
        Symbol(systemImage, size = 20.dp, tint = if (on) Palette.onAccent else Palette.text)
    }
}

private fun statusText(voice: VoiceState, working: Boolean) = when (voice.phase) {
    VoicePhase.Starting -> "Connecting"
    VoicePhase.Reconnecting -> "Reconnecting"
    VoicePhase.Speaking -> "Speaking"
    VoicePhase.Failed -> "Can't listen"
    VoicePhase.Interrupted -> "Paused"
    VoicePhase.Ended -> "Ending"
    VoicePhase.Listening -> if (voice.muted) "Muted" else if (working) "Working, listening" else "Listening"
}

/** Seconds for the connecting segment's trip there and back. */
private const val CONNECTING_PERIOD = 2.4f

/**
 * The dotted line in the call bar: it follows your voice while listening, ripples while the bot
 * talks, breathes while it works, and rests as a still row of dots otherwise, in the ink color so a dark
 * bot's line stays visible on the dark bar. While the call connects it shows
 * an indeterminate progress line instead (a short segment gliding back and forth along a faint track,
 * resting at the left with reduced motion), and fades back to the dots.
 */
@Composable internal fun LevelDots(level: Float, speaking: Boolean, working: Boolean, connecting: Boolean, modifier: Modifier) {
    val still = reduceMotion()
    val tick by rememberAnimationTick(!still)
    val accent = Palette.accent
    val mix by animateFloatAsState(if (connecting) 1f else 0f, if (still) snap() else Motion.fade(), label = "Connecting")
    Canvas(modifier) {
        // Within the hour: in seconds since the phone started a Float is too coarse to move smoothly.
        val time = (tick % 3_600_000_000_000) / 1e9f
        if (mix > 0.01f) connectingLine(accent, mix, time, still)
        val spacing = 8.dp.toPx()
        val width = 2.5.dp.toPx()
        val count = if (mix < 0.99f) maxOf(1, (size.width / spacing).toInt()) else 0
        for (i in 0 until count) {
            val wave = (sin(i * 0.55f - time * 6f) + 1) / 2
            val amount = when {
                speaking -> 0.5f + 0.5f * wave
                level > 0.05f -> maxOf(0.2f, level) * (0.45f + 0.55f * wave)
                working -> 0.25f * ((sin(time * 2.4f) + 1) / 2)
                else -> 0.08f
            }
            val height = 4.dp.toPx() + amount * (size.height - 4.dp.toPx())
            drawRoundRect(accent.copy(alpha = (0.5f + 0.5f * amount) * (1 - mix)),
                Offset(i * spacing + spacing / 2 - width / 2, (size.height - height) / 2), Size(width, height), CornerRadius(width / 2))
        }
    }
}

/** The connecting line at `alpha`: a faint track and a segment a third its length gliding back and forth, at the left when `still`. */
private fun DrawScope.connectingLine(accent: Color, alpha: Float, time: Float, still: Boolean) {
    val mid = size.height / 2
    drawRoundRect(accent.copy(alpha = 0.15f * alpha), Offset(0f, mid - 0.75.dp.toPx()), Size(size.width, 1.5.dp.toPx()),
        CornerRadius(0.75.dp.toPx()))
    val segment = size.width / 3
    // A cosine turns each end smoothly instead of jumping back to the start.
    val progress = if (still) 0f else (1 - cos(2 * PI.toFloat() * time / CONNECTING_PERIOD)) / 2
    drawRoundRect(accent.copy(alpha = alpha), Offset(progress * (size.width - segment), mid - 1.75.dp.toPx()),
        Size(segment, 3.5.dp.toPx()), CornerRadius(1.75.dp.toPx()))
}
