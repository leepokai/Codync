package com.codync.android.screenshots

import com.codync.android.LinkPage
import org.junit.Test

/** The Settings tab, usage, and how bots show outside the app. */
class SettingScreensTest : Screens() {
    @Test fun settings() = screen(2100) { tap("Settings") }
    @Test fun `settings-analytics`() = screen { tap("Settings"); reach(ANALYTICS); tap(ANALYTICS) }
    @Test fun `settings-menu`() = screen { tap("Settings"); tap("System") }
    @Test fun `start-over`() = screen { tap("Settings"); reach("Start over"); tap("Start over") }
    @Test fun usage() = screen { page(LinkPage.Usage) }
    @Test fun `usage-arrange`() = screen { page(LinkPage.Usage); tap("Choose and arrange") }
    @Test fun status() = screen(1700) { tap("Settings"); tap("Show status") }
    @Test fun `status-limits`() = screen(1700) { tap("Settings"); tap("Show status"); tap("Provider usage"); tap("Usage limits") }
    @Test fun `status-team`() = screen(1700) { tap("Settings"); tap("Show status"); tap("Provider usage"); tap("Team") }
    @Test fun `status-live-update`() = screen(1700) { tap("Settings"); tap("Show status"); tap("Live update") }
    @Test fun `status-bar`() = screen(1700) { tap("Settings"); tap("Show status"); tap("Status bar") }

    private companion object {
        const val ANALYTICS = "About usage analytics"
    }
}
