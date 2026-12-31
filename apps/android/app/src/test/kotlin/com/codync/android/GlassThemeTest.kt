package com.codync.android

import android.app.Application
import android.content.ComponentName
import android.graphics.Color
import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import com.codync.android.design.CodyncTheme
import com.codync.android.design.GlassStyle
import com.codync.android.design.Palette
import com.codync.android.design.frost
import com.codync.android.design.glass
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode
import org.robolectric.annotation.GraphicsMode

/** Glass with nothing recorded behind it (a menu in a sheet) takes the new theme's color when the theme changes under it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@ConscryptMode(ConscryptMode.Mode.OFF)
class GlassThemeTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()
    private var dark by mutableStateOf(false)

    @Test fun aMenusGlassTurnsDarkWithTheTheme() = turnsDark { Modifier.glass(style = GlassStyle.Menu) }

    @Test fun aFrostedLayerTurnsDarkWithTheTheme() = turnsDark { Modifier.frost(8.dp, Palette.background) }

    private fun turnsDark(surface: @Composable () -> Modifier) {
        compose.setContent {
            CodyncTheme(dark = dark) {
                Box(Modifier.fillMaxSize().background(Palette.background), contentAlignment = Alignment.Center) {
                    Box(Modifier.size(160.dp).then(surface()))
                }
            }
        }
        val (page, glass) = colors()
        assertTrue("light at first: page $page, glass $glass", page > 180 && glass > 180)
        compose.runOnIdle { dark = true }
        val (darkPage, darkGlass) = colors()
        assertTrue("the page turns dark: $darkPage", darkPage < 90)
        assertTrue("the glass turns dark: $darkGlass", darkGlass < 90)
    }

    /** How light the page's corner and the glass's middle are. */
    private fun colors(): Pair<Int, Int> {
        compose.waitForIdle()
        val image = compose.onRoot().captureToImage().asAndroidBitmap()
        return Color.red(image.getPixel(2, 2)) to Color.red(image.getPixel(image.width / 2, image.height / 2))
    }
}
