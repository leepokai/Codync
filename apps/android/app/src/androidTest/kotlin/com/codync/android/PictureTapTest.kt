package com.codync.android

import android.graphics.Bitmap
import android.os.Build
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.design.plainButton
import java.io.File
import kotlinx.coroutines.CompletableDeferred
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test

/** A picture in a chat takes the place of its placeholder once it's read: a tap under way as it does still counts. */
class PictureTapTest {
    @get:Rule val compose = createComposeRule()

    @Before fun isolatedEmulatorOnly() { assumeTrue(Build.PRODUCT.startsWith("sdk")) }

    @Test fun aTapThatBeginsOnThePlaceholderAndEndsOnThePictureOpensIt() {
        val read = CompletableDeferred<File>()
        var taps = 0
        compose.setContent {
            Hosted {
                Box(Modifier.fillMaxSize()) {
                    RemoteImage(ImageSource("picture", "chart.png") { read.await() }, 720, AppState(previewComputer),
                        Modifier.sizeIn(maxWidth = 220.dp, maxHeight = 280.dp).plainButton { taps++ }.testTag("picture"), ContentScale.Fit)
                }
            }
        }
        val picture = compose.onNodeWithTag("picture")
        val placeholder = picture.fetchSemanticsNode().size
        picture.performTouchInput { down(center) }
        read.complete(png())
        compose.waitUntil(5_000) { picture.fetchSemanticsNode().size != placeholder }
        picture.performTouchInput { up() }
        compose.runOnIdle { assertEquals(1, taps) }
    }

    private fun png() = File.createTempFile("picture", ".png", InstrumentationRegistry.getInstrumentation().targetContext.cacheDir).apply {
        deleteOnExit()
        outputStream().use { out -> Bitmap.createBitmap(1200, 800, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, out) }
    }
}
