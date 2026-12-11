package com.codync.android.core

import kotlinx.serialization.json.decodeFromJsonElement
import org.junit.Assert.*
import org.junit.Test

class MemoryTest {
    @Test fun `a bot's memory decodes both layers, dreams, notes and the harness's own notes`() {
        val memory = WireJson.decodeFromJsonElement<BotMemory>(WireJson.parseToJsonElement("""{
            "shared": true,
            "yours": {"used": 12, "cap": 900},
            "bot": {"used": 4, "cap": 600},
            "files": {"yours": {"files": [], "folder": "/m"}, "bot": {"files": [{"bot": "b", "name": "release.md", "description": "How releases go",
                "tokens": 812, "deleted": false, "updatedAt": 5}], "folder": "/m/b"}, "cap": 800},
            "dreams": [{"id": 1, "at": 9, "undone": false, "added": [{"id": 8, "text": "Ships on Fridays"}], "archived": [],
                "files": [{"name": "release.md", "shared": false, "version": 2}]}],
            "dreamFailure": {"at": 5, "error": "Not logged in", "failures": 3},
            "projectMemory": {"path": "/home/me/.claude/projects/x/memory/MEMORY.md", "text": ""},
            "memoryRev": 41}"""))
        assertTrue(memory.shared)
        assertEquals(MemoryLayer(used = 12, cap = 900), memory.yours)
        assertEquals(812, memory.files?.bot?.files?.single()?.tokens)
        assertEquals("release.md", memory.dreams.single().files?.single()?.name)
        assertEquals("", memory.projectMemory?.text)
        assertEquals(DreamFailure(at = 5, error = "Not logged in", failures = 3), memory.dreamFailure)
    }

    @Test fun `a host that keeps no harness notes or files still decodes`() {
        val memory = WireJson.decodeFromJsonElement<BotMemory>(WireJson.parseToJsonElement("""{"shared": false,
            "yours": {"used": 0, "cap": 900}, "bot": {"used": 0, "cap": 600}, "dreams": [], "projectMemory": null}"""))
        assertNull(memory.projectMemory)
        assertNull(memory.files)
        assertNull(memory.dreamFailure)
    }

    @Test fun `notes show as folders first, then files by name, closed folders keeping their rows`() {
        val files = listOf("b.md", "codync/z.md", "a.md", "codync/feedback/x.md", "codync/feedback/a.md", "about/me.md").map { MemoryFile(name = it) }
        val shown = { open: Set<String> -> memoryTree(files, open).map {
            when (it) {
                is MemoryTreeRow.Folder -> "${it.depth} ${it.name}/ ${it.count}"
                is MemoryTreeRow.Note -> "${it.depth} ${it.name}"
            }
        } }
        assertEquals(listOf("0 about/ 1", "0 codync/ 3", "0 a.md", "0 b.md"), shown(emptySet()))
        assertEquals(listOf("0 about/ 1", "0 codync/ 3", "1 feedback/ 2", "2 a.md", "2 x.md", "1 z.md", "0 a.md", "0 b.md"),
            shown(setOf("codync/", "codync/feedback/")))
    }

    @Test fun `a line points to the note ending it`() {
        assertEquals("codync/feedback/a.md", memoryPointer("- Merge by PR → codync/feedback/a.md  "))
        assertEquals("b.md", memoryPointer("- a → then → b.md"))
        assertNull(memoryPointer("- see → b.md later"))
        assertNull(memoryPointer("- no pointer, just b.md"))
        assertNull(memoryPointer("## codync"))
    }
}
