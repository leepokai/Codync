package com.codync.android

import android.util.Size
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.codync.android.core.FilePreview
import com.codync.android.core.LinkState
import com.codync.android.core.SharedFile
import com.codync.android.core.fill
import com.codync.android.design.*

/** A shared file to preview, with the message that shared it. */
internal data class PreviewTarget(val entryId: String, val file: SharedFile)

/** A shared PDF or text file in a sheet while [target] is set, with its Share and Download buttons by the close button. */
@Composable internal fun FilePreviewSheet(target: PreviewTarget?, botId: String, state: AppState, store: AppStore, dismiss: () -> Unit) {
    PinWhileOpen(target != null)
    CodyncSheet(target, dismiss) { (entryId, file) ->
        val kind = file.previewKind ?: return@CodyncSheet
        val translate = translator()
        val download = state.fileDownloads[file.id]
        Column(Modifier.fillMaxSize().background(Palette.background)) {
            val note = download?.takeIf { it != FileDownloadState.Saved(FileDestination.Share) }?.let { detail(file, it, tr = translate) }
            ModalHeader({ ViewerTitle(file.name, note) }) {
                if (download !is FileDownloadState.Downloading) ShareButton(entryId, botId, file, store)
                DownloadButton(entryId, botId, file, state, store)
            }
            Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                PreviewBody(entryId, file, kind, state, store) { store.toggleFile(entryId, botId, file) }
            }
        }
    }
}

@Composable private fun PreviewBody(entryId: String, file: SharedFile, kind: FilePreview, state: AppState, store: AppStore,
    save: () -> Unit) {
    val context = LocalContext.current.applicationContext
    var attempt by remember(file.id) { mutableIntStateOf(0) }
    val loader = remember(file.id) { PreviewLoader(context, store, entryId, file, kind) }
    val online = state.actualConnection is LinkState.Ready
    LaunchedEffect(file.id, attempt) { loader.load(online) }
    when (val current = loader.shown) {
        is PreviewState.Loading -> PreviewNotice {
            Spinner(24.dp)
            Caption(fill(tr("{received} of {size}"), "received" to tr(formatBytes(current.received)), "size" to tr(formatBytes(file.size))))
        }
        is PreviewState.Failed -> PreviewNotice {
            Headline(tr("Couldn't open the file"))
            if (current.message.isNotEmpty()) Caption(tr(current.message))
            SecondaryButton("Retry") { attempt++ }
        }
        PreviewState.Unsupported -> PreviewNotice {
            Headline(tr("Can't preview this file here"))
            // `save` cancels a download that is running, as the header's button does.
            val busy = state.fileDownloads[file.id] is FileDownloadState.Downloading
            SecondaryButton(if (busy) "Cancel download" else "Download", action = save)
        }
        is PreviewState.Pdf -> PdfPages(current.document, loader::drawn, loader::broken)
        is PreviewState.Lines -> TextLines(current.lines)
    }
}

@Composable private fun PreviewNotice(content: @Composable () -> Unit) {
    Column(Modifier.padding(Space.s32), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.s12)) { content() }
}

@Composable private fun Headline(text: String) = Text(text, style = Type.headline, color = Palette.text, textAlign = TextAlign.Center)

@Composable private fun Caption(text: String) =
    Text(text, style = Type.subheadline, color = Palette.secondary, textAlign = TextAlign.Center)

/** The pages in a column, drawn as they come on screen; two fingers zoom to 4x, and a page that can't be drawn ends it. */
@Composable private fun PdfPages(document: PdfDocument, drawn: () -> Unit, broken: () -> Unit) {
    var zoom by remember(document) { mutableFloatStateOf(1f) }
    BoxWithConstraints(Modifier.fillMaxSize().background(Palette.field).pointerInput(document) {
        awaitEachGesture {
            do {
                // Ahead of the pages' scrolling, so a pinch neither scrolls them nor drags the sheet.
                val event = awaitPointerEvent(PointerEventPass.Initial)
                if (event.changes.count { it.pressed } > 1) {
                    zoom = (zoom * event.calculateZoom()).coerceIn(1f, 4f)
                    event.changes.forEach { it.consume() }
                }
            } while (event.changes.any { it.pressed })
        }
    }) {
        // ponytail: drawn once at twice the screen's width and scaled, so deep zoom softens; redraw per zoom if it matters.
        val pixels = minOf(constraints.maxWidth, 1024) * 2
        val width = maxWidth
        val minRatio = constraints.maxWidth * zoom / MAX_PAGE_HEIGHT
        Box(Modifier.horizontalScroll(rememberScrollState())) {
            LazyColumn(Modifier.width(width * zoom).fillMaxHeight(), contentPadding = PaddingValues(Space.s12),
                verticalArrangement = Arrangement.spacedBy(Space.s12)) {
                itemsIndexed(document.pages) { index, size -> PdfPage(document, index, size, pixels, minRatio, drawn, broken) }
            }
        }
    }
}

/** The tallest a page's box gets, in pixels: a layout can't measure one much taller (Compose's `Constraints` hold
 *  a height under 65535 beside a wide width), so a page claiming more is fitted inside it. */
private const val MAX_PAGE_HEIGHT = 60_000f

@Composable private fun PdfPage(document: PdfDocument, index: Int, size: Size, pixels: Int, minRatio: Float,
    drawn: () -> Unit, broken: () -> Unit) {
    val page by produceState<androidx.compose.ui.graphics.ImageBitmap?>(null, document, index, pixels) {
        value = document.render(index, pixels)?.asImageBitmap()
        if (value == null) broken() else drawn()
    }
    Box(Modifier.fillMaxWidth().aspectRatio((size.width.toFloat() / size.height).coerceAtLeast(minRatio)).background(Palette.white)) {
        page?.let { Image(it, contentDescription = "${index + 1}", Modifier.fillMaxSize(), contentScale = ContentScale.Fit) }
    }
}

/** The file's text as it is, selectable; nothing in it is rendered or run. */
@Composable private fun TextLines(lines: List<String>) {
    SelectionContainer {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(Space.s16)) {
            items(lines) { Text(it, style = Type.caption, fontFamily = FontFamily.Monospace, color = Palette.text) }
        }
    }
}
