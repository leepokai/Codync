package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/** A conversation between two sides or more, bots or threads ([Bot.conversation]): a group the lists don't show, opened from
 *  its capsule. [peer] is the other side when it isn't on this computer; [level] what its side session here runs at now;
 *  [threads] the members that are threads, which no list shows; [sides] everyone who talks there, as its page names them. */
@Serializable
data class BotConversation(val peer: ConversationPeer? = null, val level: String? = null, val threads: List<ConversationThread> = emptyList(),
    val sides: List<Party> = emptyList())

/** A side of a conversation, named as the others may see it (a title the host hides never shows; iOS `Party`).
 *  [bot]: whose avatar marks it (a thread's is its bot's); null for one that isn't on this computer. */
@Serializable
data class Party(val id: String = "", val name: String = "", val bot: String? = null)

/** [label]: its name apart from [place], the computer it is on. */
@Serializable
data class ConversationPeer(val id: String = "", val name: String = "", val label: String? = null, val place: String? = null)

/** A thread that is one of the sides: [id] its row, [botId] its bot. */
@Serializable
data class ConversationThread(val id: String = "", val taskId: String = "", val title: String = "", val botId: String = "")

/** What a conversation or a turn is held to, in the pickers' word and symbol. None at Allow, the normal level, which is
 *  never written out, and for a word this app doesn't know. */
enum class HeldLevel(val label: String, val symbol: String) {
    Auto("Auto", "checkmark.shield"), Ask("Ask", "hand.raised");

    companion object {
        fun of(word: String?): HeldLevel? = entries.firstOrNull { it.name.lowercase() == word }
    }
}

/** One round of a conversation, or work handed out, in a chat or thread that is a side of it (`data.conversation`): what its
 *  capsule says. [id]: the page it opens, null for work whose page is gone or never was; [name]: the other side's, or the
 *  title of handed out [work]; [bot]: the bot on this computer whose mark that side shows (a thread's is its bot's);
 *  [app]: the outside app whose thread it is. [brought]: a conclusion or an outcome came of it here. [words]: what came of
 *  it, when it has no page to open. [with]: each of several it leads to, empty for one; [group]: it leads to a group, whose
 *  name [name] is. */
data class ConversationLink(val id: String?, val name: String, val bot: String? = null, val app: String? = null, val topic: String? = null,
    val state: RoundState? = null, val level: HeldLevel? = null, val work: Boolean = false, val brought: Boolean = false, val words: String? = null,
    val with: List<Asked> = emptyList(), val group: Boolean = false) {
    /** A talk that is over and brought nothing here: it goes into the one line such talks in a row fold into. */
    val foldsAway: Boolean get() = !work && !brought && state != RoundState.Waiting
}

/** The round this entry is the capsule of; null for one that isn't a notice or words the host put in a thread. */
val Entry.conversationLink: ConversationLink? get() {
    val told = kind == "user" && data.word("from") == "host"
    if (kind != "notice" && !told) return null
    oldHostHome()?.let { return it }
    val link = data["conversation"] as? JsonObject ?: return null
    val old = link.oldHostLink(told, data.word("conversationAnchor"))
    return ConversationLink(link.word("id"), link.word("name").orEmpty(), link.word("bot"), (link["app"] as? JsonObject)?.word("label"),
        link.word("topic"), RoundState.of(link.word("state")) ?: old?.state, HeldLevel.of(link.word("level")), work = link.word("work") == "true" || old?.work == true,
        brought = link.word("brought") == "true" || old?.brought == true, words = link.word("words"), with = link.asked("with"), group = link.word("group") == "true")
}

/** The entry of its page a capsule opens at: its round's divider. */
val Entry.conversationAnchor: String? get() = data.word("conversationAnchor")

/** How a capsule shows where its round stands: [label] is a phrase to look up, null for a state this app doesn't know.
 *  [attention]: a card there waits on the user. */
data class CapsuleState(val label: String?, val attention: Boolean, val waiting: Boolean, val failed: Boolean)

/** [page]: the conversation it opens, for a card in it that waits on the user. Each of several says how it stands, so of
 *  all of them only what none of them says. */
fun ConversationLink.capsuleState(page: Bot?): CapsuleState {
    val waiting = state == RoundState.Waiting
    val attention = waiting && (page?.waiting ?: 0) > 0
    val said = with.isNotEmpty() && state != RoundState.Stopped
    return CapsuleState(if (attention) "Waiting for you" else state?.label.takeUnless { said }, attention, waiting && !attention && !said,
        failed = state == RoundState.Failed)
}

/** The mark a capsule shows for its other side. */
sealed interface ConversationMark {
    data object Thread : ConversationMark
    data class Avatar(val bot: Bot) : ConversationMark
}

/** In a chat or thread of the bot [owner]: the other side's bot, or a thread's own mark where that bot is the reader's,
 *  whose avatar is all over the chat already. Null for a side that isn't on this computer. */
fun ConversationLink.mark(owner: String, bots: List<Bot>): ConversationMark? {
    val side = bots.firstOrNull { it.id == bot }
    if (work || (bot == owner && side?.name != name)) return ConversationMark.Thread
    return side?.let { ConversationMark.Avatar(it) }
}

internal fun JsonObject.word(name: String) = (this[name] as? JsonPrimitive)?.contentOrNull
