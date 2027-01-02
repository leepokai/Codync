package com.codync.android

import com.codync.android.core.GroupBar
import com.codync.android.core.GroupDraft
import com.codync.android.core.GroupHome
import com.codync.android.core.RemoteBot

/** A new group while it is put together (iOS `NewGroupPlan`): who is picked, which computer it is made on, and who can't join them. */
internal class NewGroupPlan(val offer: NewGroupOffer, picked: List<NewGroupOffer.Key>, chosen: String?) {
    /** The picked bots that are still there, in the order they were picked. */
    val choices: List<NewGroupOffer.Choice> = offer.choices(picked)
    private val picks = choices.map { it.pick }
    val home: GroupHome = offer.homes.home(picks, chosen)

    /** The user chose the computer. */
    val chosen: Boolean = chosen != null && home.computer?.id == chosen

    /** Why each bot that can't join the picked ones can't, in the rows' order. */
    val bars: Map<NewGroupOffer.Key, GroupBar> = buildMap {
        for (choice in offer.places.flatMap { it.bots }) {
            if (choice.key !in picked) offer.homes.bar(choice.pick, picks, chosen)?.let { put(choice.key, it) }
        }
    }

    /** "Alice, Bob": what the group is called while no name is typed. */
    val defaultName: String get() = choices.joinToString(", ") { it.face.name }

    /** What its computer is asked to make: its own bots, and the addresses it knows the others by. */
    fun draft(name: String): GroupDraft {
        val (own, others) = choices.partition { it.pick.computer == home.computer?.id }
        val remote = others.mapNotNull { choice -> home.computer?.let { offer.homes.address(choice.pick, it) }?.let { RemoteBot(it, choice.face.name) } }
        return GroupDraft(name = name.ifBlank { defaultName }, members = own.map { it.pick.bot }, remote = remote.ifEmpty { null })
    }

    /** What there is to say under the bots: why some can't join, each reason once, then what one of another computer needs. */
    fun notes(tr: (String) -> String): List<String> {
        val across = home.computer?.let { on -> picks.any { it.computer != on.id } } == true
        return bars.values.map { it.words(tr) }.distinct() + listOfNotNull(tr("A bot on another computer takes part once you allow it there.").takeIf { across })
    }

    /** What keeps the picked bots from being a group now, or others from joining them. */
    val barriers: Set<GroupBarrier> get() = buildSet {
        (bars.values + listOfNotNull(home.bar)).mapTo(this) { it.barrier }
        if (home.computer?.live == false) add(GroupBarrier.Offline)
    }
}

private val GroupBar.barrier: GroupBarrier get() = when (this) {
    is GroupBar.Update -> GroupBarrier.Update
    is GroupBar.Apart -> GroupBarrier.Apart
    is GroupBar.Account -> GroupBarrier.Account
    is GroupBar.Away -> GroupBarrier.Offline
    is GroupBar.Kept -> GroupBarrier.Kept
}
