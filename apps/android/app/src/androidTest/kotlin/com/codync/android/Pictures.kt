package com.codync.android

import android.graphics.Bitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.captureToImage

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
