package com.codync.android.screenshots

import com.codync.android.LinkPage
import com.codync.android.SharedContent
import com.codync.android.share
import org.junit.Test

/** The Bots tab, and what opens from it. */
class BotScreensTest : Screens() {
    @Test fun bots() = screen()
    @Test fun `bots-by-status`() = screen(1500) { tap(FILTER); tap("Group by status"); back() }
    @Test fun `bots-filter-menu`() = screen { tap(FILTER) }
    @Test fun `bots-offline`() = screen { unplug() }
    @Test fun `bots-sections`() = screen(1300, twist = {
        tell("""{"sections": true, "leadChoice": true}""")
        tell("pacer", """{"lead": true}""")
        tell("scout", """{"pinned": true}""")
        tell("relay", """{"section": "Release"}""")
        tell("ship", """{"section": "Release"}""")
        tell("reviewer", """{"hidden": true}""")
    }) { page(LinkPage.Workflows); hold("Weekly release"); tap("Pin"); tap("Bots"); reach("Hidden, 1 bot"); tap("Hidden, 1 bot") }
    @Test fun `bots-empty`() = screen(twist = { forget() })
    @Test fun `bots-update`() = screen(twist = { tell("""{"version": "1.0.0"}""") })
    @Test fun `bots-update-app`() = screen(twist = { tell("""{"minApp": "99.0.0"}""") })
    @Test fun search() = screen { tap("Search"); type("re") }
    @Test fun `new-menu`() = screen { tap("New") }
    @Test fun `new-bot`() = screen(1500) { tap("New"); tap("New bot") }
    @Test fun `new-bot-failed`() = screen(1500, twist = { refuse("createBot", "Claude Code isn't installed.") }) { tap("New"); tap("New bot"); type("Mile"); tap("Create") }
    @Test fun `new-group`() = screen { tap("New"); tap("New group chat") }
    @Test fun `roster-menu`() = screen(menu = { hold("Relay") })
    @Test fun `bot-section`() = screen { hold("Relay"); tap("Move to section"); tap("New section…") }
    @Test fun `bot-editor`() = screen(4200) { hold("Relay"); tap("Edit profile") }
    @Test fun `edit-group`() = screen { hold("Ship room"); tap("Edit group") }
    @Test fun `new-session`() = screen { hold("Relay"); tap("New session") }
    @Test fun `delete-bot`() = screen { hold("Relay"); tap("Delete") }
    @Test fun share() = screen(1500) {
        accounts.share(SharedContent("The New Year week fix is in.", listOf(FilesApp.file("pace-notes.md"))))
        settle()
        tap("Relay")
    }

    private companion object {
        const val FILTER = "Computers, 2 connected. Filter conversations"
    }
}
