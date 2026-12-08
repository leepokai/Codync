package com.codync.android.core

import kotlinx.serialization.json.decodeFromJsonElement
import org.junit.Assert.*
import org.junit.Test

class MemoryEditsTest {
    @Test fun `remembering the person is the host's word, else the switch from an older host`() {
        val bot = { json: String -> WireJson.decodeFromString<Bot>(json) }
        assertFalse(bot("""{"id":"b","rememberPerson":true,"rememberingPerson":false}""").remembersPerson)
        assertFalse(bot("""{"id":"b","rememberPerson":false}""").remembersPerson)
        assertTrue(bot("""{"id":"b"}""").remembersPerson)
    }

    @Test fun `tokens count each CJK character and four others as one, as the host does`() {
        assertEquals(0, memoryTokens(""))
        assertEquals(1, memoryTokens("abcd"))
        assertEquals(2, memoryTokens("abcde"))
        assertEquals(2, memoryTokens("台北"))
        assertEquals(3, memoryTokens("台北 ab"))
        // A character past the BMP is one code point, one token.
        assertEquals(1, memoryTokens("𠀀"))
    }

    @Test fun `the first known warning is the notice`() {
        assertNull(memoryWarningNotice(emptyList()))
        assertNull(memoryWarningNotice(listOf("later")))
        assertEquals("Saved. This line is long for MEMORY.md.", memoryWarningNotice(listOf("too_long", "full")))
        assertEquals("Saved. This note is over 2,000 tokens.", memoryWarningNotice(listOf("file_too_long")))
        assertEquals("Saved. MEMORY.md is over its size; dreaming will move detail into notes.", memoryWarningNotice(listOf("full")))
    }

    @Test fun `an edit answers saved or the file as it is now`() {
        val saved = WireJson.decodeFromJsonElement<MemoryEditResult>(WireJson.parseToJsonElement(
            """{"saved": true, "file": "MEMORY.md", "hash": "h", "warnings": ["full"]}"""))
        assertTrue(saved.saved)
        assertNull(saved.conflict)
        val conflict = WireJson.decodeFromJsonElement<MemoryEditResult>(WireJson.parseToJsonElement(
            """{"conflict": {"file": "a.md", "content": null, "hash": null}}"""))
        assertFalse(conflict.saved)
        assertEquals(MemoryConflict("a.md"), conflict.conflict)
    }

    @Test fun `a note's detail and a fact's source decode`() {
        val detail = WireJson.decodeFromJsonElement<MemoryFileDetail>(WireJson.parseToJsonElement("""{"description": "d", "body": "b",
            "file": "a.md", "shared": false, "content": "---", "hash": "h", "path": "/p", "versions": [{"id": 3, "bot": "b", "name": "a.md",
            "content": "x", "author": "bot", "authorBot": "b", "cause": "edit", "at": 9, "rev": 2}]}"""))
        assertEquals("h", detail.hash)
        assertEquals(3L, detail.versions.single().id)
        val entry = WireJson.decodeFromJsonElement<MemoryEntry>(WireJson.parseToJsonElement(
            """{"id": 1, "text": "t", "source": {"text": "I live in Taipei", "at": 5, "botId": "b", "entryId": "e"}}"""))
        assertEquals("I live in Taipei", entry.source?.text)
    }

    @Test fun `import notes group by type and start checked unless imported or about a person the bot forgets`() {
        val sources = WireJson.decodeFromJsonElement<MemoryImportSources>(WireJson.parseToJsonElement("""{"sources": [{"folder": "/code/app/",
            "topic": "app", "memory": "/m", "notes": [
            {"file": "u.md", "type": "user", "description": "d", "tokens": 3, "as": "about-you/u.md", "shared": true, "imported": false},
            {"file": "r.md", "type": "reference", "as": "app/reference/r.md"},
            {"file": "f.md", "type": "feedback", "as": "app/feedback/f.md", "imported": true},
            {"file": "p.md", "type": "project", "as": "app/p.md"}]}]}"""))
        val source = sources.sources.single()
        assertEquals("app", source.title)
        assertEquals(listOf("Feedback", "Project", "Reference", "About you"), memoryImportGroups(source.notes).map { it.first })
        val (user, reference, feedback) = source.notes
        assertEquals("about-you/u.md", user.destination)
        assertTrue(user.pickedByDefault(null))
        assertFalse(user.pickedByDefault(false))
        assertTrue(reference.pickedByDefault(false))
        assertFalse(feedback.pickedByDefault(true))
    }

    @Test fun `skip reasons read as the sheet says them`() {
        assertEquals("Refused by the safety check", memoryImportSkipText("prompt_link"))
        assertEquals("This bot doesn't use what your bots share", memoryImportSkipText("about_you"))
        assertEquals("A note with that name exists", memoryImportSkipText("exists"))
        assertEquals("Couldn't import", memoryImportSkipText("failed"))
    }
}
