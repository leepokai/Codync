package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.semantics.clearAndSetSemantics
import com.codync.android.core.GroupBar
import com.codync.android.core.GroupComputer
import com.codync.android.core.GroupHome
import com.codync.android.core.fill
import com.codync.android.design.*

/**
 * Which computer a new group is made on, one of those its bots are on (iOS `GroupComputerSection`). Its place and height never
 * change, so that the rows under it stay where they are while bots are picked.
 */
@Composable internal fun GroupComputerSection(plan: NewGroupPlan, choose: (String) -> Unit) {
    val tr = translator()
    val (offer, home) = plan.offer to plan.home
    val on = home.computer
    val picked = plan.choices.isNotEmpty()
    Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        CardSection {
            row {
                Box(contentAlignment = Alignment.CenterStart) {
                    // As tall as the row gets, whatever it says.
                    Hidden { ValueRow("Computer", "Pick a bot first") }
                    for (place in offer.places) Hidden { ValueRow("Computer") { ChoicePill(place.computer.name) } }
                    ValueRow("Computer") {
                        when {
                            on == null -> Text(tr(if (picked) "None" else "Pick a bot first"), style = Type.body, color = Palette.tertiary)
                            // Only the menu says which computers are offline: of the one in the pill the line under the row does.
                            home.options.size > 1 -> ChoicePicker(on.id, home.options.map { it.id to choiceName(it, tr) }, choose,
                                label = "Computer", shown = on.name, verbatim = true, offered = { id -> home.options.any { it.id == id && it.live } })
                            else -> Text(on.name, style = Type.body, color = Palette.secondary, maxLines = 2)
                        }
                    }
                }
            }
        }
        Box(Modifier.padding(horizontal = Space.s2)) {
            for (words in homeLines(offer, tr)) Hidden { HomeLine(words, good = true) }
            homeLine(home, picked, tr)?.let { HomeLine(it, good = on?.live == true) }
        }
    }
}

/** [content] takes its room, and nobody sees or hears it. */
@Composable private fun Hidden(content: @Composable () -> Unit) = Box(Modifier.alpha(0f).clearAndSetSemantics {}) { content() }

@Composable private fun HomeLine(words: String, good: Boolean) = Text(words, style = Type.caption, color = if (good) Palette.secondary else Palette.attention)

private fun choiceName(computer: GroupComputer, tr: (String) -> String) =
    if (computer.live) computer.name else fill(tr("{name} (offline)"), "name" to computer.name)

/** What stands under the row: what the computer means for the group, or why the group can't be made. */
private fun homeLine(home: GroupHome, picked: Boolean, tr: (String) -> String): String? {
    val on = home.computer
    return when {
        !picked -> null
        on == null -> home.bar?.words(tr)
        on.live -> works(on.name, tr)
        else -> connect(on.name, orChoose = home.options.any { it.live }, tr)
    }
}

/** Every sentence that can stand there. Which of them is the tallest hangs on where its lines break. */
private fun homeLines(offer: NewGroupOffer, tr: (String) -> String): Set<String> = offer.places.flatMapTo(mutableSetOf()) { place ->
    val name = place.computer.name
    val bot = place.bots.map { it.face.name }.maxByOrNull { it.length }.orEmpty()
    val bars = listOf(GroupBar.Update(name), GroupBar.Kept(name, bot)) + offer.places.filter { it !== place }.flatMap { other ->
        listOf(GroupBar.Apart(name, other.computer.name), GroupBar.Account(name, other.computer.name))
    }
    listOf(works(name, tr), connect(name, orChoose = true, tr)) + bars.map { it.words(tr) }
}

private fun works(computer: String, tr: (String) -> String) =
    fill(tr("The group works only while {computer} is on and awake."), "computer" to computer)

private fun connect(computer: String, orChoose: Boolean, tr: (String) -> String) = fill(
    tr(if (orChoose) "Connect {computer} to create the group, or choose another computer." else "Connect {computer} to create the group."),
    "computer" to computer,
)

/** What to do so that they can share a group. */
internal fun GroupBar.words(tr: (String) -> String): String = when (this) {
    is GroupBar.Update -> fill(tr("Update Codync on {computer} first: its version can't share a group with other computers."), "computer" to computer)
    is GroupBar.Apart -> fill(tr("{computer} and {other} aren't in the same network. Set it up on a computer: Codync → Settings → Network"),
        "computer" to computer, "other" to other)
    is GroupBar.Account -> fill(tr("Sign in to the same account on {computer} and {other}, and turn on Reach from anywhere on both."),
        "computer" to computer, "other" to other)
    is GroupBar.Away -> connect(computer, orChoose = false, tr)
    is GroupBar.Kept -> fill(tr("{bot} isn't offered to the network, so only a group on {computer} can have it."), "bot" to bot, "computer" to computer)
}
