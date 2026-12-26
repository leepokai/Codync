package com.codync.android

import android.util.LruCache
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.unit.IntSize
import kotlin.math.abs

/**
 * The pictures in chats' rows (iOS `ChatPictures`): how large each one shows, known before it is drawn so its row keeps its
 * height, and the ones drawn lately, so a row that scrolls back into view has its picture at once.
 */
internal object ChatPictures {
    /** The long side a row's picture is decoded to, about. */
    const val ROW_PIXELS = 720

    // About 30 pictures at a row's size.
    private val drawn = object : LruCache<String, ImageBitmap>(64 * 1024 * 1024) {
        override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
    }
    // Null for a picture whose file isn't here: the disk is asked once, then again once it is ([fetched]).
    private val sizes = mutableMapOf<String, IntSize?>()

    /** The picture's size: as its message says it, else as read before, else from its file on this phone. Null for one no
     *  computer or phone measured yet. */
    fun size(source: ImageSource): IntSize? {
        val (width, height) = source.width to source.height
        if (width != null && height != null && width > 0 && height > 0) return IntSize(width, height)
        if (source.id in sizes) return sizes[source.id]
        return source.cached()?.let(AttachmentFiles::pictureSize).also { sizes[source.id] = it }
    }

    /** [source]'s file came, for whatever shows it: a size its message doesn't say is in it now. */
    fun fetched(source: ImageSource) {
        if (sizes[source.id] == null) sizes.remove(source.id)
    }

    fun image(source: ImageSource): ImageBitmap? = drawn[source.id]

    fun keep(source: ImageSource, image: ImageBitmap) {
        drawn.put(source.id, image)
        if (sizes[source.id] == null) sizes[source.id] = IntSize(image.width, image.height)
    }

    /** The phone runs short of memory. */
    fun trim() = drawn.evictAll()
}

/** Whether [image], decoded smaller, takes the place kept for a picture of this size. */
internal fun IntSize.hasShapeOf(image: ImageBitmap): Boolean =
    abs(width.toLong() * image.height - height.toLong() * image.width) <= maxOf(width, height) + maxOf(image.width, image.height)

/** Where a picture of [size] goes, as large as its thumbnail of [maxPixels] is laid out. */
internal data class PicturePlace(val size: IntSize, val maxPixels: Int, val color: Color) : Painter() {
    override val intrinsicSize: Size = AttachmentFiles.sample(size.width, size.height, maxPixels)
        .let { Size((size.width / it).coerceAtLeast(1).toFloat(), (size.height / it).coerceAtLeast(1).toFloat()) }

    override fun DrawScope.onDraw() = drawRect(color)
}
