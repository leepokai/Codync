package com.codync.android

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.icu.text.MeasureFormat
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import android.os.SystemClock
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.Crossfade
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import com.codync.android.core.VoiceProvider
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import kotlinx.coroutines.delay

/** Dictation beside send / call (iOS `Composer.micButton`): the mic and its engine menu ([menu]) in one light capsule. */
@Composable internal fun DictationButton(dictation: Dictation, store: AppStore, service: (Context) -> DictationService, height: Dp, menu: Modifier, draft: () -> String,
    edit: ((String) -> String) -> Unit) {
    val context = LocalContext.current
    val start = { dictation.start(draft(), service(context), edit) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) start() else dictation.failure = "Allow microphone access in Settings to dictate."
    }
    Row(Modifier.height(height).clip(Capsule()).background(Palette.bubbleAgent), verticalAlignment = Alignment.CenterVertically) {
        val (source, pressed) = rememberPress()
        val label = tr("Dictate")
        Box(Modifier.size(height).pressScale(pressed).clickable(source, null, role = Role.Button) {
            if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) start()
            else permission.launch(Manifest.permission.RECORD_AUDIO)
        }.semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
            Symbol("mic", size = 18.dp, tint = Palette.secondary)
        }
        DictationEngineMenu(store, menu.height(height))
    }
}

/** What a dictation that didn't start or ended early opens: Voice chat settings for a missing provider key, else why. */
@Composable internal fun DictationNotices(dictation: Dictation, state: AppState, store: AppStore) {
    CodyncSheet(dictation.needsKey, { dictation.needsKey = false }) { VoiceChatSettings(state, store) }
    NoticeDialog("Couldn't dictate", dictation.failure != null, { dictation.failure = null }, dictation.failure)
}

/** Beside the mic, in its capsule: which speech dictation uses, on-device or a provider on the user's own key. */
@Composable private fun DictationEngineMenu(store: AppStore, modifier: Modifier) {
    val choices = remember { store.voiceChoices() }
    var engine by remember { mutableStateOf(choices.dictation) }
    DropdownMenu({
        listOf(MenuItem("On device", selected = engine == null) { engine = null; choices.dictation = null }) +
            VoiceProvider.entries.map { provider -> MenuItem(provider.title, selected = engine == provider) { engine = provider; choices.dictation = provider } }
    }, modifier, label = "Dictation engine") {
        // The capsule's end is part of the tap area, away from the mic, as on the iPhone.
        Symbol("chevron.up", Modifier.padding(end = Space.s6).width(20.dp).wrapContentWidth(), size = 12.dp, tint = Palette.secondary)
    }
}

/**
 * A dictation in progress, in the message box's row beside its send (iOS `DictationBar`): an X that drops it, the voice as
 * it is recorded over all the width between, and stop. The same bar says that a recording waits for its transcript.
 */
@Composable internal fun DictationBar(dictation: Dictation, height: Dp, modifier: Modifier = Modifier) {
    Row(modifier.height(height), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        BarButton("xmark", "Discard dictation", height, dictation::discard)
        Crossfade(dictation.transcribing, Modifier.weight(1f), Motion.morph(), label = "Dictation phase") { transcribing ->
            Row(Modifier.fillMaxWidth().height(height), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s8, Alignment.CenterHorizontally)) {
                if (transcribing) {
                    Spinner(14.dp)
                    Text(tr("Transcribing…"), Modifier.weight(1f, fill = false), style = Type.subheadline, color = Palette.secondary, maxLines = 1,
                        overflow = TextOverflow.Ellipsis)
                } else {
                    VoiceWave(dictation.level, Modifier.weight(1f).height(height - Space.s12).listeningTime(dictation.startedAt))
                    BarButton("stop.fill", "Stop dictating", height, dictation::finish)
                }
            }
        }
    }
}

/** What a screen reader says of the wave: that it listens, and for how long, which the bar itself doesn't show. */
@Composable private fun Modifier.listeningTime(startedAt: Long): Modifier {
    val listening = tr("Listening")
    var now by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    LaunchedEffect(startedAt) { while (true) { now = SystemClock.elapsedRealtime(); delay(1_000) } }
    val seconds = ((now - startedAt) / 1_000).coerceAtLeast(0)
    val parts = listOfNotNull(Measure(seconds / 60, MeasureUnit.MINUTE).takeIf { seconds >= 60 }, Measure(seconds % 60, MeasureUnit.SECOND))
    val time = MeasureFormat.getInstance(appLocale(), MeasureFormat.FormatWidth.WIDE).formatMeasures(*parts.toTypedArray())
    return semantics { contentDescription = listening; stateDescription = time }
}

/** One of the bar's round buttons, on a fill that shows in the dark too. */
@Composable private fun BarButton(symbol: String, label: String, height: Dp, action: () -> Unit) {
    val (source, pressed) = rememberPress()
    val spoken = tr(label)
    Box(Modifier.size(height).pressScale(pressed).clip(Capsule()).background(Palette.fieldStrong)
        .clickable(source, null, role = Role.Button, onClick = action).semantics { contentDescription = spoken }, contentAlignment = Alignment.Center) {
        Symbol(symbol, size = 14.dp, tint = Palette.text)
    }
}
