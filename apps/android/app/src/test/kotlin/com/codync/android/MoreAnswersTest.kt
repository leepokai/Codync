package com.codync.android

import com.codync.android.core.MarketConnector
import com.codync.android.core.MarketSkill
import java.io.IOException
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the More tab's search asks its computer; CodyncUI's `MoreSearchTests` checks the same. */
class MoreAnswersTest {
    private var away = false
    /** What the registry finds for any words: the connectors on each of its pages, by name. */
    private var pages = listOf(listOf("pdf"))
    private val asked = mutableListOf<String>()
    private val answers = MoreAnswers(ConnectorCatalog({ it.name }) { search, cursor ->
        answer(search + cursor.orEmpty()) {
            val page = cursor?.toInt() ?: 0
            pages[page].map { MarketConnector("io.example/$it", it, options = emptyList()) } to "${page + 1}".takeIf { page + 1 < pages.size }
        }
    }) { answer("skills") { listOf(MarketSkill("pdf", "pdf", "Read and fill in forms")) } }

    /** The computer's answer to [question]; while it is away, none. */
    private fun <T> answer(question: String, said: () -> T): T {
        asked += question
        if (away) throw IOException("Can't reach the computer.")
        return said()
    }

    /** Everything the computer is asked as [words] are typed. */
    private suspend fun ask(words: String) {
        answers.loadSkills()
        answers.search(words)
    }

    private fun names(words: String) = answers.connectors(words).map { it.title }

    private fun assertFound() {
        assertEquals(listOf("pdf"), answers.skills.map { it.source })
        assertEquals(listOf("pdf"), names("pdf"))
        assertFalse(answers.waitsFor("pdf"))
        assertNull(answers.error)
    }

    @Test fun whatAComputerCouldntAnswerWhileAwayIsAskedAgainOnceItIsBack() = runTest {
        away = true
        ask("pdf")
        assertFalse(answers.waitsFor("pdf"))
        assertEquals("Can't reach the computer.", answers.error)

        away = false
        ask("pdf")
        assertFound()
    }

    @Test fun whatTheSearchFoundStaysWhenItsComputerGoesAwayAndComesBack() = runTest {
        ask("pdf")
        for (gone in listOf(true, false)) {
            away = gone
            ask("pdf")
            assertFound()
        }
        assertEquals("nothing it answered is asked again", listOf("skills", "pdf"), asked)
    }

    @Test fun whatWasFoundForOtherWordsIsNoResultOfTheOnesTypedNow() = runTest {
        ask("pdf")
        assertFound()
        // The registry answers for the new words later: until then, their search has found nothing.
        assertTrue(answers.waitsFor("slack"))
        assertEquals(emptyList<String>(), names("slack"))

        pages = listOf(listOf("slack"))
        ask("slack")
        assertFalse(answers.waitsFor("slack"))
        assertEquals(listOf("slack"), names("slack"))
    }

    @Test fun aSearchIsOnlyOverOnceTheSkillsAndEveryPageOfTheRegistryAreIn() = runTest {
        pages = listOf(emptyList(), listOf("pdf"))
        answers.search("pdf")
        assertTrue("the skills aren't in yet", answers.waitsFor("pdf"))
        answers.loadSkills()
        // The first page has nothing to install, and the registry goes on.
        assertFalse(answers.waitsFor("pdf"))
        assertEquals(emptyList<String>(), names("pdf"))
        assertEquals("1", answers.next)
        answers.loadMore()
        assertFound()
        assertNull(answers.next)
    }

    @Test fun aPageOfTheRegistryThatFailedIsAskedAgainAndKeepsTheOnesBeforeIt() = runTest {
        pages = listOf(listOf("pdf"), listOf("pdf-tools"))
        ask("pdf")
        away = true
        answers.loadMore()
        // It says so in place of the page it waits for, which Try again then asks for.
        assertNotNull(answers.error)
        assertNull(answers.next)
        assertEquals(listOf("pdf"), names("pdf"))

        away = false
        ask("pdf")
        assertNull(answers.error)
        assertEquals(listOf("pdf", "pdf-tools"), names("pdf"))
        assertEquals(listOf("skills", "pdf", "pdf1", "pdf1"), asked)
    }

    @Test fun aSearchClosedWithoutAnAnswerCountsAsFailedAndSaysWhy() = runTest {
        away = true
        ask("pdf")
        assertEquals(AnalyticsEvent.MoreSearched(MoreSearch.Failed, MoreSearchError.Unreachable), answers.closing("pdf", found = false, online = false))
        // The computer is there and the registry isn't; what other lists found doesn't hide that.
        assertEquals(AnalyticsEvent.MoreSearched(MoreSearch.Failed, MoreSearchError.Catalog), answers.closing("pdf", found = true, online = true))

        away = false
        ask("pdf")
        assertEquals(AnalyticsEvent.MoreSearched(MoreSearch.Left), answers.closing("pdf", found = true, online = true))
        assertEquals(AnalyticsEvent.MoreSearched(MoreSearch.Nothing), answers.closing("pdf", found = false, online = true))
    }
}
