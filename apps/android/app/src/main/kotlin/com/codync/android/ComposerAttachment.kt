package com.codync.android

import android.webkit.MimeTypeMap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.OutgoingFile
import com.codync.android.core.fill
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private val THUMBNAIL = 112.dp

/** A file going out with the next message, removable before it's sent (iOS `ComposerAttachment`): an image as a thumbnail, any other file as a chip. */
@Composable internal fun ComposerAttachment(file: OutgoingFile, remove: () -> Unit) {
    val expectsImage = remember(file.name) {
        MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.name.substringAfterLast('.', "").lowercase())?.startsWith("image/") == true
    }
    val pixels = with(LocalDensity.current) { THUMBNAIL.roundToPx() }
    var image by remember(file.path) { mutableStateOf<ImageBitmap?>(null) }
    var loaded by remember(file.path) { mutableStateOf(false) }
    LaunchedEffect(file.path, pixels) {
        image = thumbnail(file, pixels)
        loaded = true
    }
    val shown = image
    val label = fill(tr("Image attachment: {name}"), "name" to file.name)
    if (shown != null || expectsImage && !loaded) Box(Modifier.size(THUMBNAIL)) {
        Box(Modifier.fillMaxSize().clip(RoundedRectangle(Radius.l)).background(Palette.surface)
            .semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
            if (shown != null) Image(shown, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
            else Symbol("photo", size = 20.dp, tint = Palette.secondary)
        }
        RemoveButton(file.name, Palette.white, Modifier.align(Alignment.TopEnd).padding(Space.s4).clip(Capsule()).background(Palette.shade), remove)
    } else Row(Modifier.clip(Capsule()).background(Palette.surface).padding(start = Space.s10, end = Space.s4, top = Space.s4, bottom = Space.s4),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        Symbol(AttachmentIcon.symbol(file.name), size = 18.dp, tint = Palette.secondary)
        Text(file.name, Modifier.widthIn(max = 160.dp), style = Type.footnote, color = Palette.text, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
        RemoveButton(file.name, Palette.secondary, action = remove)
    }
}

@Composable private fun RemoveButton(name: String, tint: Color, modifier: Modifier = Modifier, action: () -> Unit) {
    val (source, pressed) = rememberPress()
    val label = fill(tr("Remove {name}"), "name" to name)
    Box(modifier.size(28.dp).pressScale(pressed).clickable(source, null, role = Role.Button, onClick = action)
        .semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
        Symbol("xmark", size = 15.dp, tint = tint)
    }
}

/** The file as a downsampled picture, off the main thread; null when it isn't one Android can decode. */
private suspend fun thumbnail(file: OutgoingFile, pixels: Int): ImageBitmap? = withContext(Dispatchers.IO) {
    // Not a picture (or one Android can't read): it shows as a file chip instead.
    try { AttachmentFiles.thumbnail(File(file.path), pixels).asImageBitmap() } catch (_: IOException) { null }
}
