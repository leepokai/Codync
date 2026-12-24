package com.codync.android

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Rect
import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import androidx.activity.ComponentActivity
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.graphics.ColorUtils
import com.codync.android.core.*
import com.codync.android.design.CodyncTheme
import com.codync.android.design.OverlayRoot
import kotlin.math.roundToInt
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test

/** An artifact full size, on a page that brings its own colors. */
class ArtifactViewerTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val bot = Bot("artifact-viewer", "Scout")
    private val artifact = Artifact("report", bot.id, "Weekly report", 1)

    /** A white page in the dark theme, a black one in the light: the title lies on the header's wash, not on a page of its own shade. */
    @Test fun theTitleAndButtonsReadOverALightAndADarkPageAtItsTopAndScrolled() {
        assumeTrue(Build.PRODUCT.startsWith("sdk"))
        val store = previewStore()
        var dark by mutableStateOf(false)
        // With a page from the start: what stands in for one that is still to come never stops moving.
        var artifacts by mutableStateOf(ArtifactCache().store(artifact, page(Color.BLACK)))
        compose.runOnUiThread { compose.activity.enableEdgeToEdge() }
        compose.setContent {
            CodyncTheme(dark) {
                OverlayRoot {
                    ArtifactViewer(OpenArtifact(bot.id, artifact.id, artifact.title, null), bot, AppState(previewComputer, artifacts = artifacts), store) {}
                }
            }
        }
        val title = compose.onNodeWithText(artifact.title)
        val buttons = listOf("Close artifact", "Share artifact").map { compose.onNodeWithContentDescription(it) }
        for (theme in listOf(false, true)) for (ground in listOf(Color.WHITE, Color.BLACK)) {
            dark = theme
            artifacts = artifacts.store(artifact.copy(updatedAt = System.nanoTime()), page(ground))
            var (shot, mark) = shown(ground)
            for (scrolled in listOf(false, true)) {
                if (scrolled) {
                    compose.runOnUiThread { checkNotNull(compose.activity.window.decorView.firstWebView()).scrollBy(0, 300.dp.px) }
                    shot = shown(ground, at = mark - 300.dp.px).first
                }
                val where = "${if (theme) "dark" else "light"} app, ${if (ground == Color.WHITE) "white" else "black"} page, ${if (scrolled) "scrolled" else "at its top"}"
                val reads = contrast(shot, title)
                assertTrue("The title reads at $reads:1 ($where)", reads >= 4.5)
                for (button in buttons) contrast(shot, button, inset = 11.dp).let { assertTrue("A button reads at $it:1 ($where)", it >= 3) }
            }
        }
    }

    private fun page(ground: Int) = """<!doctype html><meta name="viewport" content="width=device-width"><body style="margin:0;background:${css(ground)}">
        <div style="height:600px"></div><div style="height:40px;background:${css(MARK)}"></div><div style="height:2400px"></div>"""

    private fun css(color: Int) = "#%06x".format(color and 0xFFFFFF)

    private val Dp.px get() = (value * compose.density.density).roundToInt()

    /** The screen once it stands still with the page's mark showing on [ground], [at] that height if one is given; and where it shows. */
    private fun shown(ground: Int, at: Int? = null): Pair<Bitmap, Int> {
        var last: Bitmap? = null
        var mark = -1
        compose.waitUntil(30_000) {
            val shot = compose.onRoot().pictureOrNull()
            val still = shot != null && last?.sameAs(shot) == true
            last = shot
            if (still) mark = (0 until shot.height).firstOrNull { shot.getPixel(shot.width / 2, it) == MARK } ?: -1
            still && mark > 0 && shot.getPixel(shot.width / 2, mark - 2) == ground && (at == null || mark in at - 2..at + 2)
        }
        return checkNotNull(last) to mark
    }

    /** The least contrast [node]'s ink has with the ground beside it, at each height; [inset] leaves a button's glyph of its glass. */
    private fun contrast(shot: Bitmap, node: SemanticsNodeInteraction, inset: Dp = 0.dp): Double {
        val box = node.fetchSemanticsNode().boundsInRoot.run { Rect(left.toInt(), top.toInt(), right.toInt(), bottom.toInt()) }.apply { inset(inset.px, inset.px) }
        fun ground(y: Int) = shot.getPixel(box.left - 4.dp.px, y)
        val rows = box.top until box.bottom
        // The core of its strokes: their soft edges are part ground.
        val ink = rows.flatMap { y -> (box.left until box.right).map { x -> shot.getPixel(x, y) to ground(y) } }
            .maxBy { (pixel, ground) -> ColorUtils.calculateContrast(pixel, ground) }.first
        return rows.minOf { ColorUtils.calculateContrast(ink, ground(it)) }
    }

    private fun View.firstWebView(): WebView? =
        this as? WebView ?: (this as? ViewGroup)?.let { group -> (0 until group.childCount).firstNotNullOfOrNull { group.getChildAt(it).firstWebView() } }

    private companion object {
        const val MARK = 0xFF3366CC.toInt()
    }
}
