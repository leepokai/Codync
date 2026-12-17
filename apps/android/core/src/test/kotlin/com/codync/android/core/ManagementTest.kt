package com.codync.android.core

import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

class ManagementTest {
    @Test fun `group edits preserve agent settings and member order in existing host contracts`() {
        val roster = listOf(Bot("a", "Ada"), Bot("b", "Grace"))
        val draft = GroupDraft(members = listOf("b", "a", "b"), pinned = true)
        val payload = draft.body(roster)
        assertEquals("Grace, Ada", payload.getValue("name").jsonPrimitive.content)
        assertEquals(listOf(JsonPrimitive("b"), JsonPrimitive("a")), payload.getValue("members").jsonArray.toList())
        assertEquals("group", payload.getValue("kind").jsonPrimitive.content)
        for (key in listOf("backend", "cwd", "connectors", "skills", "mode", "model", "notify", "hidden")) assertFalse(key in payload)
        val existing = Bot("group", "Team", kind = "group", members = listOf("a"), pinned = true)
        assertEquals("group", GroupDraft.from(existing).body(roster).getValue("id").jsonPrimitive.content)
    }

    @Test fun `unavailable members and nested groups cannot silently change a saved roster`() {
        for (members in listOf(emptyList(), listOf("missing"), listOf("nested"), listOf("deleted"))) {
            assertFails<IllegalArgumentException> { GroupDraft(members = members).body(listOf(
                Bot("nested", "Team", kind = "group"), Bot("deleted", "Gone", deleted = true))) }
        }
    }

    @Test fun `shared spaces accept remote members alongside local bots and group peer bots by computer`() {
        val roster = listOf(Bot("a", "agent a"))
        val remote = RemoteMember("agent-b@mac-b", "Agent b", "mac-b", "coral", "star")
        val draft = GroupDraft(name = "", members = listOf("a"), remoteMembers = listOf(remote))
        val payload = draft.body(roster)
        assertEquals("agent a, Agent b", payload.getValue("name").jsonPrimitive.content)
        assertEquals(1, payload.getValue("remoteMembers").jsonArray.size)

        val space = Bot("space-1", "work", kind = "group", members = listOf("a"), remoteMembers = listOf(remote), sharedSpace = SharedSpace("1", "home", "mac-a", 1))
        assertTrue(space.isSharedSpace)
        assertEquals(2, space.groupMemberCount)
        assertEquals(2, space.memberBots(roster).size)

        val network = NetworkView(
            joined = true,
            networks = listOf(
                NetworkInfo(
                    id = "n1",
                    name = "home",
                    computers = listOf(
                        NetworkComputer("mac-a", me = true, online = true, agents = listOf(NetworkAgent("a", "agent a", "codync"))),
                        NetworkComputer("mac-b", me = false, online = true, agents = listOf(
                            NetworkAgent("agent-b", "Agent b", "codync", "agent-b@mac-b", "coral", "star"),
                            NetworkAgent("cli", "CLI", "claude"),
                        )),
                    ),
                ),
            ),
        )
        val groups = network.remoteBotGroups(true)
        assertEquals(1, groups.size)
        assertEquals(0, network.remoteBotGroups(false).size)
        assertEquals("mac-b", groups[0].computer)
        assertEquals(listOf("agent-b@mac-b"), groups[0].bots.map(RemoteMember::address))
    }
}
