package com.codync.android

import android.app.Application
import android.content.ComponentName
import android.graphics.Bitmap
import android.graphics.Color
import android.util.Base64
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.test.core.app.ApplicationProvider
import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.CustomIcon
import com.codync.android.core.GroupOwner
import com.codync.android.design.CodyncTheme
import com.codync.android.design.OverlayRoot
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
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

/** The page of a group that another computer has, which here is only read. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@ConscryptMode(ConscryptMode.Mode.OFF)
class GroupElsewhereTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()

    @Test fun `a group with an icon of its own shows it in place of its members`() {
        val application = ApplicationProvider.getApplicationContext<Application>()
        val computer = Computer("fixture", "Studio", "fixture")
        val store = AppStore(application, LocalStore(application), computer, "local", 0, SupervisorJob(), {}, { _, _, _ -> })
        val owner = GroupOwner("laptop", "here", "g1")
        var group by mutableStateOf(Bot("group", "Launch", kind = "group", members = listOf("scout"), ownedBy = owner))
        compose.setContent {
            CodyncTheme(false) {
                OverlayRoot { GroupElsewhere(AppState(computer, loading = false, bots = listOf(Bot("scout", "Scout"), group)), group, owner, store) }
            }
        }
        assertEquals("its members at first", 0, magenta())
        compose.runOnIdle { group = group.copy(customIcon = icon()) }
        assertTrue("then its icon", magenta() > 0)
    }

    /** How much of the page is of the icon's color, which nothing else on it has. */
    private fun magenta(): Int {
        compose.waitForIdle()
        val page = compose.onRoot().captureToImage().asAndroidBitmap()
        return (0 until page.height).sumOf { y -> (0 until page.width).count { x -> page.getPixel(x, y) == Color.MAGENTA } }
    }

    private fun icon(): CustomIcon {
        val picture = Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.MAGENTA) }
        val png = ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
        return CustomIcon("data:image/png;base64," + Base64.encodeToString(png, Base64.NO_WRAP))
    }
}
