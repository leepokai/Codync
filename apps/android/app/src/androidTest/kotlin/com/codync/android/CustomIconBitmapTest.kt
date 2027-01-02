package com.codync.android

import android.graphics.Color
import com.codync.android.design.customAvatarBitmap
import com.codync.android.design.customIconBitmap
import org.junit.Assert.*
import org.junit.Test

class CustomIconBitmapTest {
    @Test fun originalAndTintedImagesKeepAspectRatioAndShareDecodedPixels() {
        val source = redIcon(2, 1)
        assertSame(customIconBitmap(source), customIconBitmap(source))
        val original = requireNotNull(customAvatarBitmap(source, false, 16, Color.BLUE))
        val tinted = requireNotNull(customAvatarBitmap(source, true, 16, Color.BLUE))
        assertEquals(Color.RED, original.getPixel(8, 8))
        assertEquals(Color.BLUE, tinted.getPixel(8, 8))
        assertEquals(0, Color.alpha(original.getPixel(8, 0)))
        assertEquals(0, Color.alpha(tinted.getPixel(8, 0)))
    }

    @Test fun malformedAndOversizedImagesUseTheBuiltInFallback() {
        for (source in listOf("https://example.com/image.png", "data:image/png;base64,iVBORw0KGgo=", redIcon(257, 1))) {
            assertNull(customIconBitmap(source))
            assertNull(customAvatarBitmap(source, false, 32, Color.BLUE))
        }
    }
}
