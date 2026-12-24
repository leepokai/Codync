package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Entry
import com.codync.android.core.SharedFile
import com.codync.android.core.fill
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import kotlin.math.roundToInt
import kotlin.math.sign
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** A file a bot shared, as iOS `FileDownloadCard`: an image shows itself (tap for full size), a voice note plays, then its
 *  name and size, and a button to download it to the phone's Downloads (or cancel). One accessibility element:
 *  `<name>, <caption>` plus the actions. Holding it opens its message's `menu`, with Share; an image's copies the picture
 *  or its name. */
@Composable internal fun FileDownloadCard(entry: Entry, file: SharedFile, menu: MessageMenu, state: AppState, store: AppStore) {
    val context = LocalContext.current
    val focus = LocalFocusManager.current
    var viewing by remember { mutableStateOf(false) }
    var previewing by remember { mutableStateOf(false) }
    val player = if (file.playsInChat) rememberSharedAudio(entry, file, store) else null
    val scope = rememberCoroutineScope()
    val translate = translator()
    val download = state.fileDownloads[file.id]
    val busy = download is FileDownloadState.Downloading
    val caption = detail(file, download, player, translate)
    val play = { player?.let { scope.launch { it.toggle() } }; Unit }
    val save = { store.toggleFile(entry.id, entry.botId, file) }
    val share = { store.shareFile(entry.id, entry.botId, file) }
    val view = if (file.showsAsImage) ({ viewing = true }) else null
    val preview = if (file.previewKind != null) ({ previewing = true }) else null
    Column(Modifier.fillMaxWidth().contextActions(reactions = menu.reactions, onClick = { focus.clearFocus(); preview?.invoke() }) {
        previewItems(preview) + menu.items((if (file.showsAsImage) imageCopyItems(store, file.imageSource(entry.id, store)) else listOf(textCopyItem(context, entry.text))) +
            shareItems(busy, share))
    }.clip(RoundedRectangle(Radius.l)).background(Palette.bubbleAgent)
        .clearAndSetSemantics {
            contentDescription = "${file.name}, $caption"
            audioSeek(player)
            customActions = listOfNotNull(
                preview?.let { open -> CustomAccessibilityAction(translate("Preview")) { open(); true } },
                player?.let { audio -> CustomAccessibilityAction(translate(if (audio.phase == AudioPhase.Playing) "Pause" else "Play")) { play(); true } },
                CustomAccessibilityAction(translate(if (busy) "Cancel download" else "Download")) { save(); true },
                CustomAccessibilityAction(translate("Share")) { share(); true }.takeUnless { busy },
                view?.let { open -> CustomAccessibilityAction(translate("View")) { open(); true } })
            val (label, run) = when (cardAction(file)) {
                CardAction.View -> "View" to { viewing = true }
                CardAction.Play -> (if (player?.phase == AudioPhase.Playing) "Pause" else "Play") to play
                CardAction.Preview -> "Preview" to { previewing = true }
                CardAction.Download -> (if (busy) "Cancel download" else "Download") to { save(); Unit }
            }
            onClick(label = translate(label)) { run(); true }
        }.padding(Space.s14), verticalArrangement = Arrangement.spacedBy(Space.s12)) {
        if (file.showsAsImage) SharedImage(file, entry.id, ChatPictures.ROW_PIXELS, state, store, Modifier.sizeIn(maxHeight = 280.dp)
            .clip(RoundedRectangle(Radius.s)).plainButton { viewing = true })
        FileRow(file, download, player, caption, save, play)
    }

    SharedImageSheet(file.takeIf { viewing }, entry, menu, state, store) { viewing = false }
    FilePreviewSheet(PreviewTarget(entry.id, file).takeIf { previewing }, entry.botId, state, store) { previewing = false }
}

/** What a double tap on a shared file's card runs: a picture opens, a sound plays, a previewable file previews,
 *  anything else downloads. */
internal enum class CardAction { View, Play, Preview, Download }

internal fun cardAction(file: SharedFile): CardAction = when {
    file.showsAsImage -> CardAction.View
    file.playsInChat -> CardAction.Play
    file.previewKind != null -> CardAction.Preview
    else -> CardAction.Download
}

/** Preview, first in a previewable file's menu. */
internal fun previewItems(preview: (() -> Unit)?) = listOfNotNull(preview?.let { MenuItem("Preview", icon = "eye", action = it) })

@Composable private fun FileRow(file: SharedFile, download: FileDownloadState?, audio: SharedAudio?, caption: String,
    save: () -> Unit, play: () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        if (audio != null) SharedAudioButton(audio, play) else Symbol(AttachmentIcon.symbol(file.name), size = 24.dp, tint = Palette.secondary)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(file.name, style = Type.subheadline.semibold, color = Palette.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(caption, style = Type.caption2, color = if (audio?.phase == AudioPhase.Failed) Palette.danger else Palette.secondary)
            if (audio != null && audio.duration > 0.0) AudioProgress(audio)
        }
        Box(Modifier.size(48.dp).plainButton(action = save), contentAlignment = Alignment.Center) {
            Symbol(if (download is FileDownloadState.Downloading) "xmark" else "arrow.down.to.line", size = 20.dp, tint = Palette.text)
        }
    }
}

/** The progress bar of a playing voice note, filled left to right, read again about four times a second while it
 *  plays; as wide as [modifier] lets it, the whole row by default. Tap or drag it to move there: its 48 dp touch strip
 *  overflows the 4 dp bar without taking up layout, as the play button's does. */
@Composable internal fun AudioProgress(audio: SharedAudio, modifier: Modifier = Modifier.fillMaxWidth()) {
    LaunchedEffect(audio, audio.phase) {
        audio.syncElapsed()
        while (audio.phase == AudioPhase.Playing) {
            delay(250)
            audio.syncElapsed()
        }
    }
    val seekTo = { x: Float, width: Int -> audio.seek(audio.duration * (x / width).coerceIn(0f, 1f)) }
    Box(modifier.height(4.dp), contentAlignment = Alignment.CenterStart) {
        Box(Modifier.fillMaxWidth().requiredHeight(48.dp)
            .pointerInput(audio) { detectTapGestures { seekTo(it.x, size.width) } }
            .pointerInput(audio) { detectHorizontalDragGestures { change, _ -> seekTo(change.position.x, size.width) } },
            contentAlignment = Alignment.CenterStart) {
            Box(Modifier.fillMaxWidth().height(4.dp).clip(Capsule()).background(Palette.tertiary)) {
                Box(Modifier.fillMaxWidth((audio.elapsed / audio.duration).toFloat().coerceIn(0f, 1f)).height(4.dp).clip(Capsule()).background(Palette.text))
            }
        }
    }
}

/** Seconds TalkBack's adjust moves a voice note's playhead, as VoiceOver's on iOS and the arrow keys on desktop. */
private const val SEEK_STEP = 5.0

/** TalkBack reads a voice note's position and moves it five seconds (swipe up/down or the volume keys) once its length is known. */
internal fun SemanticsPropertyReceiver.audioSeek(audio: SharedAudio?) {
    if (audio == null || audio.duration <= 0.0) return
    val elapsed = audio.elapsed.toFloat()
    progressBarRangeInfo = ProgressBarRangeInfo(elapsed, 0f..audio.duration.toFloat())
    setProgress { audio.seek(seekStepTarget(audio.elapsed, it.compareTo(elapsed))); true }
}

/** Where an accessibility adjust toward `direction` (its sign; 0 at either end) moves a playhead at `elapsed`: one [SEEK_STEP]
 *  that way, whatever value the service asked for, so every note moves alike whatever its length. */
internal fun seekStepTarget(elapsed: Double, direction: Int): Double = elapsed + SEEK_STEP * direction.sign

/** Seconds as `m:ss` (`h:mm:ss` past an hour). */
internal fun clock(seconds: Double): String {
    val total = seconds.roundToInt()
    return if (total >= 3600) "%d:%02d:%02d".format(total / 3600, total / 60 % 60, total % 60) else "%d:%02d".format(total / 60, total % 60)
}

/** A shared file's download button, on its card and in its viewer: saves it to Downloads (again after a failure or a save),
 *  or cancels the download under way. In the image viewer (`inViewer`) its end is reported. */
@Composable internal fun DownloadButton(entryId: String, botId: String, file: SharedFile, state: AppState, store: AppStore, inViewer: Boolean = false) {
    val busy = state.fileDownloads[file.id] is FileDownloadState.Downloading
    IconButton(translator()(if (busy) "Cancel download" else "Download") + " " + file.name, if (busy) "xmark" else "arrow.down.to.line",
        tint = Palette.text) {
        if (busy) store.cancelFile(file.id) else store.saveFile(entryId, botId, file, ended = if (inViewer) ::reportViewerDownload else null)
    }
}

/** A shared file's share button in its viewer: downloads it into the share sheet. */
@Composable internal fun ShareButton(entryId: String, botId: String, file: SharedFile, store: AppStore) {
    IconButton(translator()("Share") + " " + file.name, "square.and.arrow.up", tint = Palette.text) { store.shareFile(entryId, botId, file) }
}

/** Download, or Cancel download while it runs, in a shared file's menu. */
internal fun downloadItem(busy: Boolean, save: () -> Unit) =
    MenuItem(if (busy) "Cancel download" else "Download", icon = if (busy) "xmark" else "arrow.down.to.line", action = save)

/** Share, in a shared file's menu: downloads it into the share sheet (Download saves it to the phone). Not offered while the
 *  file downloads, which a second action on it can't join. */
internal fun shareItems(busy: Boolean, share: () -> Unit) =
    if (busy) emptyList() else listOf(MenuItem("Share", icon = "square.and.arrow.up", action = share))

/** How a download from the image viewer ended (any failure is a `transfer` there). */
private fun reportViewerDownload(error: FileSaveError?) =
    Analytics.capture(AnalyticsEvent.ImagePreviewAction(ImageAction.Download, ImageFrom.Viewer, error?.let { ImageError.Transfer }))

/** A shared file's caption: a player failure, then how its download goes, then the sound's progress, then its size. */
internal fun detail(file: SharedFile, download: FileDownloadState?, audio: SharedAudio? = null, tr: (String) -> String = { it }): String {
    if (audio?.phase == AudioPhase.Failed) return tr("Couldn't play. Tap to retry.")
    val size = tr(formatBytes(file.size))
    val progress = audio?.takeIf { it.duration > 0.0 }?.let { "${clock(it.elapsed)} / ${clock(it.duration)}" }
    return when (download) {
        is FileDownloadState.Downloading -> fill(tr("{received} of {size}"), "received" to tr(formatBytes(download.received)), "size" to size)
        is FileDownloadState.Failed -> "${tr(download.message)} ${tr("Tap to retry.")}"
        is FileDownloadState.Saved -> "${progress ?: size} · ${tr(if (download.to == FileDestination.Downloads) "Saved to Downloads" else "Downloaded")}"
        null -> progress ?: size
    }
}
