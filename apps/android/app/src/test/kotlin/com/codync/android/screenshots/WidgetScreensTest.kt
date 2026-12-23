package com.codync.android.screenshots

import android.app.Application
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProviderInfo
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.widget.FrameLayout
import android.widget.RemoteViews
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.glance.appwidget.compose
import androidx.test.core.app.ApplicationProvider
import com.codync.android.BotsWidget
import com.codync.android.CodyncWidget
import com.codync.android.CodyncWidgetReceiver
import com.codync.android.ProviderWidget
import com.codync.android.ProviderWidgetReceiver
import com.codync.android.R
import com.codync.android.TeamWidget
import com.codync.android.TeamWidgetReceiver
import com.codync.android.UsageWidget
import com.codync.android.WidgetConfigurationActivity
import org.junit.Test
import org.robolectric.Shadows.shadowOf

/** The home screen's widgets on what the app last read, each in its three sizes. */
class WidgetScreensTest : Screens() {
    @Test fun `widget-usage`() = screen { show { Launcher(ProviderWidget(), it) } }
    @Test fun `widget-limits`() = screen { show { Launcher(UsageWidget(), it) } }
    @Test fun `widget-bots`() = screen { show { Launcher(BotsWidget(), it) } }
    @Test fun `widget-team`() = screen { show { Launcher(TeamWidget(), it) } }
    @Test fun `widget-empty`() = screen(paired = false) { show { Launcher(ProviderWidget(), it) } }
    @Test fun `widget-loading`() = screen { show { Launcher(TeamWidget(), it) { context, _ -> RemoteViews(context.packageName, R.layout.widget_loading) } } }

    @Test fun `widget-usage-edit`() = screen(menu = { edit(ProviderWidgetReceiver::class.java) })
    @Test fun `widget-team-edit`() = screen(menu = { edit(TeamWidgetReceiver::class.java) })

    /** The launcher's Edit on a widget of [kind]. */
    private fun StoryApp.edit(kind: Class<out CodyncWidgetReceiver>) {
        val phone = ApplicationProvider.getApplicationContext<Application>()
        shadowOf(AppWidgetManager.getInstance(phone)).addBoundWidget(WIDGET, AppWidgetProviderInfo().apply { provider = ComponentName(phone, kind) })
        beside(Intent(phone, WidgetConfigurationActivity::class.java).putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, WIDGET))
    }

    /** A home screen: it is handed the same [views] as the phone's own, and shows them in the room its grid has for [widget]. */
    @Composable private fun Launcher(widget: CodyncWidget, dark: Boolean,
        views: suspend (Context, DpSize) -> RemoteViews = { context, size -> widget.compose(context, size = size) }) {
        val app = LocalContext.current
        val context = remember(dark) { app.themed(dark) }
        Column(Modifier.fillMaxSize().background(WALLPAPER).systemBarsPadding().padding(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            for (size in widget.sizeMode.sizes) {
                val drawn by produceState<RemoteViews?>(null, context) { value = views(context, size) }
                AndroidView(::FrameLayout, Modifier.size(size.cells())) { cell ->
                    cell.removeAllViews()
                    drawn?.let { cell.addView(it.apply(context, cell)) }
                }
            }
        }
    }

    private fun Context.themed(dark: Boolean): Context = createConfigurationContext(Configuration(resources.configuration).apply {
        uiMode = uiMode and Configuration.UI_MODE_NIGHT_MASK.inv() or if (dark) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
    })

    /** What a 4 by 5 grid on this phone gives a widget that asks for this much: two or four cells either way. */
    private fun DpSize.cells() = DpSize(if (width < 230.dp) 180.dp else 380.dp, if (height < 230.dp) 180.dp else 380.dp)

    private companion object {
        val WALLPAPER = Color(0xFF7D8B99)
        const val WIDGET = 1
    }
}
