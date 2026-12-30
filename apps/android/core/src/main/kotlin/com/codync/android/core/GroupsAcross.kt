package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonObject

// Groups with bots of several of the user's computers (docs/plans/remote-computers-and-groups/groups.md). One computer has
// the group; the ones whose bots take part show it as a row of their own, read from that one.

/** The computer that has a group, on the row of one whose bots take part. */
@Serializable data class GroupOwner(
    val computer: String,
    /** Whether that computer can be read from the one this row is on: `connecting`, `here`, `away` or `refused`. */
    val reach: String = "connecting",
    /** The group's id there. */
    val group: String = "",
) {
    val isHere: Boolean get() = reach == "here"
    /** Not known yet: any other word than those three reads as this one. */
    val isConnecting: Boolean get() = reach !in setOf("here", "away", "refused")

    /** Why the group can't be read now; null while it can. */
    fun unreadable(tr: (String) -> String): String? = when (reach) {
        "here" -> null
        "away" -> fill(tr("{computer} has this group and is away. Its messages show again once it's back, and what you write goes then."), "computer" to computer)
        "refused" -> fill(tr("{computer} has this group and doesn't share it now. Update Codync there, and sign in to the same account on both."), "computer" to computer)
        else -> fill(tr("Connecting to {name}…"), "name" to computer)
    }
}

/** A bot of another computer, by the address a group knows it by (`name@computer`): one in it ([state]), or one it could take
 *  in ([online], [cloud]; `groupBots`). */
@Serializable data class RemoteBot(
    val id: String,
    val name: String = "",
    val about: String = "",
    val avatarColor: String = "gray",
    val avatarShape: String = "blob",
    val computer: String = id.substringAfterLast('@'),
    /** `asking`: its computer hasn't heard of it yet; `pending`: the user has yet to allow it there; `allowed`. */
    val state: String = "asking",
    val online: Boolean = false,
    /** Its computer is a cloud one, whose provider can read what the group says. */
    val cloud: Boolean = false,
) {
    /** It as the screens draw and name any other. */
    val face: Bot get() = Bot(id = id, name = name.ifEmpty { id }, description = about, avatarColor = avatarColor, avatarShape = avatarShape)

    /** What its row in the group says of it. */
    fun line(tr: (String) -> String): String = fill(tr(when (state) {
        "allowed" -> "On {computer}"
        "pending" -> "Allow it on {computer}"
        else -> "Asked once {computer} is back"
    }), "computer" to computer)

    /** What its row says in a group's form: how it stands among [members], the group's as its computer has them now. One
     *  only just picked, which nobody was asked about yet, says where it is. */
    fun standing(members: List<RemoteBot>, tr: (String) -> String): String =
        (members.firstOrNull { it.id == id } ?: copy(state = "allowed")).line(tr)
}

/** The bots in a `groupBots` answer. */
fun groupCandidates(answer: JsonElement): List<RemoteBot> = WireJson.decodeFromJsonElement(answer.jsonObject.getValue("bots"))

/** How many bots take part in a group, wherever they are. */
val Bot.memberCount: Int get() = members.size + remoteMembers.size

/** The bot [id] names: one here, or one of another computer in a group. */
fun List<Bot>.side(id: String?): Bot? = firstOrNull { it.id == id }
    ?: if (id == null || '@' !in id) null else asSequence().flatMap { it.remoteMembers }.firstOrNull { it.id == id }?.face

/** [member] as a message mentions it: by its address where another of these has its name. */
fun List<Bot>.mention(member: Bot): String =
    if ('@' in member.id && any { it.id != member.id && it.name.equals(member.name, ignoreCase = true) }) member.id else member.name

/** The computer that has the group and has yet to get this message, or refused it. */
val Entry.waitsFor: String? get() = data.text("waitsFor")

/** A message that has yet to reach the computer that has its group, or that one refused (`error`). */
val Entry.isUndelivered: Boolean get() = waitsFor != null && !isRemoved && (status == "queued" || status == "failed")
