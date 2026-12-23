package com.codync.android.screenshots

import android.app.NotificationManager
import androidx.test.core.app.ApplicationProvider
import com.codync.android.LinkPage
import org.junit.Test
import org.robolectric.Shadows.shadowOf

/** The Settings tab, usage, and how bots show outside the app. */
class SettingScreensTest : Screens() {
    @Test fun settings() = screen(2100) { tap("Settings") }
    @Test fun `settings-shortcuts`() = screen(2200, twist = { for (bot in listOf("pacer", "harbor")) tell(bot, """{"lead": true}""") }) { tap("Settings") }
    @Test fun `settings-analytics`() = screen { tap("Settings"); reach(ANALYTICS); tap(ANALYTICS) }
    @Test fun `settings-menu`() = screen { tap("Settings"); tap("System") }
    @Test fun `start-over`() = screen { tap("Settings"); reach("Start over"); tap("Start over") }
    @Test fun usage() = screen { page(LinkPage.Usage) }
    @Test fun `usage-arrange`() = screen { page(LinkPage.Usage); tap("Choose and arrange") }
    @Test fun status() = screen(1850) { tap("Settings"); tap("Show status") }
    @Test fun `status-limits`() = screen(1850) { tap("Settings"); tap("Show status"); tap("Provider usage"); tap("Usage limits") }
    @Test fun `status-team`() = screen(1850) { tap("Settings"); tap("Show status"); tap("Provider usage"); tap("Team") }
    @Test fun `status-live-update`() = screen(1850) { tap("Settings"); tap("Show status"); tap("Live update") }
    @Test fun `status-off`() = screen(1850) {
        val phone = ApplicationProvider.getApplicationContext<android.app.Application>()
        shadowOf(phone.getSystemService(NotificationManager::class.java)).setNotificationsEnabled(false)
        tap("Settings"); tap("Show status"); tap("Live update")
    }
    @Test fun `status-bar`() = screen(1850) { tap("Settings"); tap("Show status"); tap("Status bar") }

    private companion object {
        const val ANALYTICS = "About usage analytics"
    }
}
