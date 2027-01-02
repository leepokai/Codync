package com.codync.android

import android.graphics.Bitmap
import android.graphics.Color
import android.util.Base64
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.captureToImage
import java.io.ByteArrayOutputStream

/**
 * What a node shows now; null when the screenshot itself timed out ("Failed waiting for PixelCopy!"), as it can on a busy
 * emulator: nothing is drawn yet, so a wait around this goes on.
 */
internal fun SemanticsNodeInteraction.pictureOrNull(): Bitmap? = try {
    captureToImage().asAndroidBitmap()
} catch (error: AssertionError) {
    if (error.message?.contains("PixelCopy") != true) throw error
    null
}

/** A red picture of [width] by [height] pixels, as a bot's own icon is kept (`CustomIcon`). */
internal fun redIcon(width: Int, height: Int): String {
    val image = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.RED) }
    val png = ByteArrayOutputStream().also { image.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
    return "data:image/png;base64," + Base64.encodeToString(png, Base64.NO_WRAP)
}
