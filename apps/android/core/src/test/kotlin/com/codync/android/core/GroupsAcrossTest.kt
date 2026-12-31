package com.codync.android.core

import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class GroupsAcrossTest {
    private fun bot(json: String): Bot = WireJson.decodeFromString(json)
    private val same: (String) -> String = { it }
    private val here = Bot("r", "Rex")
    private val group = bot("""{"id":"g","kind":"group","members":["r"],"ownedBy":{"computer":"laptop","reach":"away","group":"g1"},"remoteMembers":[
        {"id":"ada@studio","name":"Ada","about":"Tests","avatarColor":"green","avatarShape":"cat","computer":"studio","state":"allowed"},
        {"id":"rex@desk","name":"Rex","computer":"desk","state":"pending"}]}""")

    @Test fun `a group says which computer has it and how its bots elsewhere stand`() {
        assertEquals(3, group.memberCount)
        assertEquals("laptop has this group and is away. Its messages show again once it's back, and what you write goes then.", group.ownedBy?.unreadable(same))
        assertEquals(listOf("On studio", "Allow it on desk"), group.remoteMembers.map { it.line(same) })
        assertEquals("only those who take part are in it", listOf("Rex", "Ada"), group.memberBots(listOf(here, group)).map { it.name })
        assertEquals("Ada", listOf(here, group).side("ada@studio")?.name)
        assertNull(listOf(here, group).side("gone@studio"))
    }

    @Test fun `a reach or state this app doesn't know never hides the group`() {
        val odd = bot("""{"id":"g","kind":"group","ownedBy":{"computer":"laptop","reach":"napping","group":"g1"},"remoteMembers":[{"id":"ada@studio","state":"odd"}]}""")
        assertEquals("Connecting to laptop…", odd.ownedBy?.unreadable(same))
        assertEquals("Asked once studio is back", odd.remoteMembers.single().line(same))
    }

    @Test fun `a bot only just picked for a group says where it is, and one in it how it stands now`() {
        val picked = groupCandidates(WireJson.parseToJsonElement("""{"bots":[{"id":"bo@studio","name":"Bo","computer":"studio","online":true}]}""")).single()
        assertEquals("On studio", picked.standing(group.remoteMembers, same))
        val asTheFormOpened = group.remoteMembers[1].copy(state = "asking")
        assertEquals("Allow it on desk", asTheFormOpened.standing(group.remoteMembers, same))
    }

    @Test fun `a bot elsewhere is mentioned by its address where another has its name`() {
        val rex = group.remoteMembers[1].face
        assertEquals("rex@desk", listOf(here, rex).mention(rex))
        assertEquals("Rex", listOf(here, rex).mention(here))
        assertEquals("Ada", listOf(here, group.remoteMembers[0].face).mention(group.remoteMembers[0].face))
    }

    @Test fun `bots of other computers are sent only where the group's computer takes them`() {
        val ada = group.remoteMembers[0]
        val sent = GroupDraft(remote = listOf(ada)).body(listOf(here))
        assertEquals(listOf("ada@studio"), sent.getValue("remoteMembers").jsonArray.map { it.jsonObject.getValue("id").jsonPrimitive.content })
        assertEquals("Ada", sent.getValue("name").jsonPrimitive.content)
        assertNull(GroupDraft(members = listOf("r")).body(listOf(here))["remoteMembers"])
        assertEquals("taking out the last one is said too", 0, GroupDraft(members = listOf("r"), remote = emptyList()).body(listOf(here)).getValue("remoteMembers").jsonArray.size)
    }

    @Test fun `what waits for another computer is told from what that one has`() {
        fun entry(data: String) = Entry("e", 1, "g", rev = 1, kind = "user", data = WireJson.parseToJsonElement(data).jsonObject)
        assertEquals(true, entry("""{"status":"queued","waitsFor":"laptop"}""").isUndelivered)
        assertEquals(true, entry("""{"status":"failed","waitsFor":"laptop","error":"No"}""").isUndelivered)
        assertEquals(false, entry("""{"status":"queued","waitsFor":"laptop","removed":true}""").isUndelivered)
        assertEquals(false, entry("""{"status":"queued"}""").isUndelivered)
    }
}
