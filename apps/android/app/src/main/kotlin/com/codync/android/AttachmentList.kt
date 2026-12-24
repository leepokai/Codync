package com.codync.android

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Files sent with a message, on the sender's side (iOS `AttachmentList`): images as pictures (tap for full size, hold for
 *  `menu` with Copy image and Copy name), other files as cards (hold for `menu` with Copy name: a message with only files
 *  has no bubble to carry the menu). */
@Composable internal fun AttachmentList(attachments: List<Attachment>, botId: String, menu: MessageMenu, state: AppState, store: AppStore) {
    var viewing by remember { mutableStateOf<Attachment?>(null) }
    Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        for (file in attachments) {
            // The tap is the picture's own button: the chat's tap-to-dismiss-keyboard takes a tap the menu's hold would leave.
            if (file.isImage) Box(Modifier.contextActions(reactions = menu.reactions) { menu.items(imageCopyItems(store, file.imageSource(botId, store))) }) {
                AttachmentImage(file, botId, ChatPictures.ROW_PIXELS, state, store, Modifier.sizeIn(maxWidth = 220.dp, maxHeight = 280.dp)
                    .clip(RoundedRectangle(Radius.l)).plainButton { viewing = file }.semantics { contentDescription = file.name })
            } else AttachmentCard(file, menu)
        }
    }
    AttachmentImageSheet(viewing, botId, menu, state, store) { viewing = null }
}

@Composable private fun AttachmentCard(file: Attachment, menu: MessageMenu) {
    val context = LocalContext.current
    Row(Modifier.clip(RoundedRectangle(Radius.l)).contextActions(reactions = menu.reactions) { menu.items(listOf(nameCopyItem(context, file.name))) }
        .background(Palette.bubbleUser).semantics(mergeDescendants = true) { }
        .padding(horizontal = Space.s12, vertical = Space.s8), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        Symbol(AttachmentIcon.symbol(file.name), size = 19.dp, tint = Palette.secondary)
        Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(file.name, style = Type.subheadline, color = Palette.text, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            Text(tr(formatBytes(file.size)), style = Type.caption2, color = Palette.tertiary)
        }
    }
}

/** A picture from the computer the viewer and its menus act on (desktop `ImageSource`): its cache id, its name, and how to
 *  fetch its original file; its size where its message says it, and its file when this phone has it. */
internal class ImageSource(val id: String, val name: String, val width: Int?, val height: Int?, val cached: () -> java.io.File?,
    val load: suspend () -> java.io.File)

internal fun Attachment.imageSource(botId: String, store: AppStore) =
    ImageSource(id, name, width, height, { store.cachedPicture(id) }) { store.attachment(botId, this) }

internal fun SharedFile.imageSource(entryId: String, store: AppStore) =
    ImageSource(id, name, width, height, { store.cachedPicture(id) }) { store.sharedFile(entryId, this) }

/** A sent image, fetched from the computer once and then read from the cache; a placeholder until then. */
@Composable internal fun AttachmentImage(file: Attachment, botId: String, maxPixels: Int, state: AppState, store: AppStore, modifier: Modifier,
    scale: ContentScale = ContentScale.Fit) = RemoteImage(file.imageSource(botId, store), maxPixels, state, modifier, scale)

/** An image a bot shared, like `AttachmentImage`. */
@Composable internal fun SharedImage(file: SharedFile, entryId: String, maxPixels: Int, state: AppState, store: AppStore, modifier: Modifier) =
    RemoteImage(file.imageSource(entryId, store), maxPixels, state, modifier, ContentScale.Fit)

/** A picture from the computer (iOS `AttachmentImage`); until it's here a placeholder of its size ([ChatPictures.size]), so a
 *  chat's rows don't move as pictures arrive. One box holds both, so `modifier`'s tap goes on when the picture takes the
 *  placeholder's place under the finger. */
@Composable internal fun RemoteImage(source: ImageSource, maxPixels: Int, state: AppState, modifier: Modifier, scale: ContentScale) {
    val bitmap = rememberRemoteImage(source, maxPixels, state)
    val size = remember(source.id) { ChatPictures.size(source) }
    Box(modifier, contentAlignment = Alignment.Center, propagateMinConstraints = true) {
        when {
            bitmap != null -> Image(bitmap, contentDescription = null, contentScale = scale)
            size != null -> {
                Image(PicturePlace(size, maxPixels, Palette.bubbleUser), contentDescription = null, contentScale = scale)
                Box(Modifier.matchParentSize(), contentAlignment = Alignment.Center) { PhotoSymbol() }
            }
            else -> ImagePlaceholder()
        }
    }
}

/** `source`'s picture, fetched from the computer into the cache and decoded to at most `maxPixels` a side; null until then. */
@Composable internal fun rememberRemoteImage(source: ImageSource, maxPixels: Int, state: AppState): ImageBitmap? {
    val inRow = maxPixels == ChatPictures.ROW_PIXELS
    // A row that scrolls back into view has its picture from the first frame.
    var image by remember(source.id, maxPixels) { mutableStateOf(if (inRow) ChatPictures.image(source) else null) }
    // Retried whenever the link changes: an image the computer couldn't send stays a placeholder, as on iOS.
    LaunchedEffect(source.id, maxPixels, state.actualConnection) {
        if (image != null) return@LaunchedEffect
        try {
            val place = if (inRow) ChatPictures.size(source) else null
            val file = source.load()
            ChatPictures.fetched(source)
            val loaded = withContext(Dispatchers.IO) { AttachmentFiles.thumbnail(file, maxPixels).asImageBitmap() }
            image = loaded
            if (inRow) {
                ChatPictures.keep(source, loaded)
                if (place == null || !place.hasShapeOf(loaded)) Analytics.capture(AnalyticsEvent.ChatPictureMoved(wrong = place != null))
            }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) { /* The placeholder stays; the next link change tries again. */ }
    }
    return image
}

/** Where a picture shows until it's here. */
@Composable internal fun ImagePlaceholder(modifier: Modifier = Modifier) {
    Box(modifier.size(160.dp, 120.dp).clip(RoundedRectangle(Radius.l)).background(Palette.bubbleUser), contentAlignment = Alignment.Center) {
        PhotoSymbol()
    }
}

@Composable private fun PhotoSymbol() = Symbol("photo", size = 20.dp, tint = Palette.tertiary)

/** The symbol for a file by its extension. */
internal object AttachmentIcon {
    fun symbol(name: String): String {
        val ext = name.substringAfterLast('.', "").lowercase()
        return when {
            isImageName(name) -> "photo"
            ext == "pdf" -> "doc.richtext"
            ext in listOf("zip", "gz", "tar", "7z") -> "doc.zipper"
            ext in listOf("mov", "mp4", "m4v") -> "film"
            isAudioName(name) -> "waveform"
            else -> "doc"
        }
    }
}

/**
 * A file size the way `ByteCountFormatter(.file)` writes it: powers of 1000, no decimals for KB, one for MB, two for GB,
 * the trailing `.0` dropped, and a size that rounds up to 1000 of a unit shown in the next one.
 */
fun formatBytes(size: Long): String {
    if (size == 0L) return "Zero KB"
    if (size < 1000) return if (size == 1L) "1 byte" else "$size bytes"
    val units = listOf("KB", "MB", "GB", "TB")
    var value = size / 1000.0
    var unit = 0
    while (unit < units.lastIndex && round(value, if (unit == 0) 0 else unit.coerceAtMost(2)) >= 1000) {
        value /= 1000
        unit++
    }
    val shown = round(value, if (unit == 0) 0 else unit.coerceAtMost(2))
    return "${trim(shown)} ${units[unit]}"
}

private fun round(value: Double, decimals: Int): Double {
    val scale = Math.pow(10.0, decimals.toDouble())
    return Math.floor(value * scale + 0.5) / scale
}

private fun trim(value: Double): String =
    if (value == value.toLong().toDouble()) value.toLong().toString() else value.toString()
