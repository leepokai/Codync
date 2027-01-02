package com.codync.android.screenshots

import com.codync.android.LinkPage
import com.codync.android.SharedContent
import com.codync.android.share
import org.junit.Test

/** The bot list, and what opens from it. */
class BotScreensTest : Screens() {
    @Test fun bots() = screen { openList() }
    @Test fun `bots-by-status`() = screen(1500) { openList(); tap(FILTER); tap("Group by status"); back() }
    @Test fun `bots-filter-menu`() = screen { openList(); tap(FILTER) }
    @Test fun `bots-wide`() = screen(800, TABLET)
    @Test fun `bots-offline`() = screen { openList(); unplug() }
    @Test fun `bots-sections`() = screen(1300, twist = {
        tell("""{"sections": true, "leadChoice": true}""")
        tell("pacer", """{"lead": true}""")
        tell("scout", """{"pinned": true}""")
        tell("relay", """{"section": "Release"}""")
        tell("ship", """{"section": "Release"}""")
        tell("reviewer", """{"hidden": true}""")
    }) { page(LinkPage.Workflows); hold("Weekly release"); tap("Pin"); tap("Bots"); openList(); reach("Hidden, 1 bot"); tap("Hidden, 1 bot") }
    @Test fun `bots-empty`() = screen(twist = { forget() }) { openList() }
    @Test fun `bots-update`() = screen(twist = { tell("""{"version": "1.0.0"}""") }) { openList() }
    @Test fun `bots-update-app`() = screen(twist = { tell("""{"minApp": "99.0.0"}""") }) { openList() }
    @Test fun `no-chat`() = screen(twist = { forget() })
    @Test fun `no-chat-update`() = screen(twist = { forget(); tell("""{"version": "1.0.0"}""") })
    @Test fun search() = screen { openList(); tap("Search"); type("re") }
    @Test fun `new-menu`() = screen { openList(); tap("New") }
    @Test fun `new-bot`() = screen(1500) { openList(); tap("New"); tap("New bot") }
    @Test fun `new-bot-failed`() = screen(1500, twist = { refuse("createBot", "Claude Code isn't installed.") }) { openList(); tap("New"); tap("New bot"); type("Mile"); tap("Create") }
    @Test fun `new-group`() = screen { newGroup() }
    @Test fun `new-group-picked`() = screen(1500) { newGroup("Pacer", "Tester") }
    @Test fun `new-group-offline`() = screen(1500) { newGroup("Builder") }
    @Test fun `new-group-apart`() = screen(1500, twist = { leaveNetworks() }) { newGroup("Pacer") }
    @Test fun `roster-menu`() = screen(menu = { hold("Relay") }) { openList() }
    @Test fun `bot-section`() = screen { openList(); hold("Relay"); tap("Move to section"); tap("New section…") }
    @Test fun `bot-editor`() = screen(4200) { openList(); hold("Relay"); tap("Edit profile") }
    @Test fun `edit-group`() = screen { openList(); hold("Ship room"); tap("Edit group") }
    @Test fun `new-session`() = screen { openList(); hold("Relay"); tap("New session") }
    @Test fun `delete-bot`() = screen { openList(); hold("Relay"); tap("Delete") }
    @Test fun share() = screen(1500) {
        accounts.share(SharedContent("The New Year week fix is in.", listOf(FilesApp.file("pace-notes.md"))))
        settle()
        tap("Relay")
    }

    /** New group chat with [bots] picked. */
    private fun StoryApp.newGroup(vararg bots: String) {
        openList()
        tap("New")
        tap("New group chat")
        bots.forEach(::tap)
    }

    private companion object {
        const val FILTER = "Computers, 2 connected. Filter conversations"
    }
}
