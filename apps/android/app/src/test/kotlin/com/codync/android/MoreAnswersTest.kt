package com.codync.android

import com.codync.android.core.MarketConnector
import com.codync.android.core.MarketSkill
import java.io.IOException
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

/** What the More tab's search asks its computer; CodyncUI's `MoreSearchTests` checks the same. */
class MoreAnswersTest {
    private var away = false
    private val asked = mutableListOf<String>()
    private val answers = MoreAnswers(ConnectorCatalog({ it.name }) { search, _ ->
        answer(search) { listOf(MarketConnector("io.example/$search", search, options = emptyList())) } to null
    }) { answer("skills") { listOf(MarketSkill("pdf", "pdf", "Read and fill in forms")) } }

    /** The computer's answer to [question]; while it is away, none. */
    private fun <T> answer(question: String, said: () -> T): T {
        asked += question
        if (away) throw IOException("Can't reach the computer.")
        return said()
    }

    private fun assertFound() {
        assertEquals(listOf("pdf"), answers.skills.map { it.source })
        assertEquals(listOf("io.example/pdf"), answers.connectors.items.items.map { it.name })
        assertFalse(answers.waitsFor("pdf"))
        assertNull(answers.error)
    }

    @Test fun whatAComputerCouldntAnswerWhileAwayIsAskedAgainOnceItIsBack() = runTest {
        away = true
        answers.loadSkills()
        answers.search("pdf", online = false)
        assertFalse(answers.waitsFor("pdf"))
        assertEquals("Can't reach the computer.", answers.error)

        away = false
        answers.loadSkills()
        answers.search("pdf", online = true)
        assertFound()
    }

    @Test fun whatTheSearchFoundStaysWhenItsComputerGoesAwayAndComesBack() = runTest {
        answers.loadSkills()
        answers.search("pdf", online = true)
        for (gone in listOf(true, false)) {
            away = gone
            answers.loadSkills()
            answers.search("pdf", online = !gone)
            assertFound()
        }
        assertEquals("nothing it answered is asked again", listOf("skills", "pdf"), asked)
    }
}
