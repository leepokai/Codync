package com.codync.android

import android.graphics.Bitmap
import android.os.Build
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.IntSize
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

/** A picture in a chat takes the place of its placeholder once it's read: the rows stay put, and a tap under way as it does still counts. */
class PictureTapTest {
    @get:Rule val compose = createComposeRule()

    @Before fun isolatedEmulatorOnly() { assumeTrue(Build.PRODUCT.startsWith("sdk")) }

    @Test fun aTapThatBeginsOnThePlaceholderAndEndsOnThePictureOpensIt() {
        val read = CompletableDeferred<File>()
        var taps = 0
        compose.setContent {
            Hosted {
                Box(Modifier.fillMaxSize()) {
                    RemoteImage(ImageSource("picture", "chart.png", width = null, height = null, cached = { null }) { read.await() }, ChatPictures.ROW_PIXELS, AppState(previewComputer),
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

    /** A chat's rows stay where they are as its pictures arrive: the message says how large each one is. */
    @Test fun aPictureKeepsItsPlaceAsItLoads() {
        val read = CompletableDeferred<File>()
        val shown = mutableStateOf(true)
        val source = ImageSource("placed", "chart.png", width = 1200, height = 800, cached = { null }) { read.await() }
        compose.setContent {
            Hosted {
                Box(Modifier.fillMaxSize()) {
                    if (shown.value) RemoteImage(source, ChatPictures.ROW_PIXELS, AppState(previewComputer),
                        Modifier.sizeIn(maxWidth = 220.dp, maxHeight = 280.dp).testTag("picture"), ContentScale.Fit)
                }
            }
        }
        val place = compose.onNodeWithTag("picture").fetchSemanticsNode().size
        read.complete(png())
        compose.waitUntil(5_000) { ChatPictures.image(source) != null }
        compose.waitForIdle()
        assertEquals(place, compose.onNodeWithTag("picture").fetchSemanticsNode().size)
        // Scrolled away and back: the same place again, its picture there at once.
        shown.value = false
        compose.waitForIdle()
        shown.value = true
        assertEquals(place, compose.onNodeWithTag("picture").fetchSemanticsNode().size)
    }

    /** A picture the Library downloaded first has its place in the chat, though its message says no size. */
    @Test fun aPictureFetchedOutsideTheChatHasItsPlaceThere() {
        val shown = mutableStateOf(false)
        var file: File? = null
        val source = ImageSource("library", "chart.png", width = null, height = null, cached = { file }) { png().also { file = it } }
        assertEquals(null, ChatPictures.size(source))
        compose.setContent { Hosted { if (shown.value) RemoteImage(source, 144, AppState(previewComputer), Modifier.testTag("picture"), ContentScale.Fit) } }
        shown.value = true
        compose.waitUntil(5_000) { ChatPictures.size(source) != null }
        assertEquals(IntSize(1200, 800), ChatPictures.size(source))
    }

    private fun png() = File.createTempFile("picture", ".png", InstrumentationRegistry.getInstrumentation().targetContext.cacheDir).apply {
        deleteOnExit()
        outputStream().use { out -> Bitmap.createBitmap(1200, 800, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, out) }
    }
}
