package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.fill
import com.codync.android.design.*
import kotlinx.coroutines.launch

/**
 * A new group chat, in the look of the page it is changed on later (iOS `NewGroupView`): its name, the computer it is made on, and
 * every bot it can take in as a row, which a tap picks or leaves out. What it works on is set later, in [GroupEditor].
 *
 * @param computers the ones it can take bots from, in the app's order.
 */
@Composable internal fun NewGroupView(computers: List<Pair<AppState, AppStore>>) {
    var name by remember { mutableStateOf("") }
    var picked by remember { mutableStateOf(emptyList<NewGroupOffer.Key>()) }
    // The computer the user chose for it, while one of its bots is picked.
    var chosen by remember { mutableStateOf<String?>(null) }
    val dismiss = LocalDismissModal.current
    val plan = NewGroupPlan(rememberNewGroupOffer(computers), picked, chosen)
    // The computer it was last to be made on, which says why it wasn't. What else goes wrong waits until the page is closed.
    var tried by remember { mutableStateOf<String?>(null) }
    fun at(id: String?) = computers.find { (state, _) -> state.computer.id == id }
    val error = at(tried)?.first?.error
    CountBarriers(plan)
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ModalHeader("New group chat") {
            if (computers.any { (state, _) -> "editor" in state.busy }) Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) { Spinner() }
            else IconButton("Create", "checkmark", enabled = plan.home.computer?.live == true) {
                // What one computer refused says nothing of the next.
                at(tried)?.second?.clearError()
                tried = plan.home.computer?.id
                at(tried)?.second?.saveGroup(plan.draft(name), failed = { plan.capture(GroupPlacement.Failed(plan.chosen)) }) {
                    plan.capture(GroupPlacement.Made(plan.chosen))
                    dismiss()
                }
            }
        }
        // Over the rows, in sight however many there are.
        AnimatedVisibility(error != null, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
            Text(tr(error.orEmpty()), Modifier.fillMaxWidth().padding(horizontal = Space.s20, vertical = Space.s8), style = Type.footnote,
                color = Palette.danger, textAlign = TextAlign.Center)
        }
        GroupPage({ GroupAvatar(plan.choices.map { it.face.avatarFace() }, 84.dp) }) {
            CardSection { row { GroupNameField(name, plan.defaultName.ifEmpty { tr("Name your group") }) { name = it } } }
            if (plan.offer.several) GroupComputerSection(plan) { chosen = it }
            NewGroupMembers(plan) { key ->
                picked = if (key in picked) picked - key else picked + key
                // It goes with the last bot of its own, and the first one's is the default again.
                if (picked.none { it.computer == chosen }) chosen = null
            }
        }
    }
}

/** Counts what the form has said can't be, each once while it is open. */
@Composable private fun CountBarriers(plan: NewGroupPlan) {
    val counted = remember { mutableSetOf<GroupBarrier>() }
    val barriers = plan.barriers
    LaunchedEffect(barriers) { for (barrier in barriers) if (counted.add(barrier)) plan.capture(GroupPlacement.Blocked(barrier)) }
}

/** Where there is no choice of computers, there is nothing to learn about it. */
private fun NewGroupPlan.capture(placement: GroupPlacement) {
    if (offer.several) Analytics.capture(AnalyticsEvent.GroupPlaced(placement, offer.places.size))
}

/**
 * Every bot offered, by computer where there are several. One that can't be in a group with the picked ones is dimmed, and why
 * stands under the rows, where a tap on it leads.
 */
@Composable private fun NewGroupMembers(plan: NewGroupPlan, toggle: (NewGroupOffer.Key) -> Unit) {
    val tr = translator()
    val scope = rememberCoroutineScope()
    val notes = remember { BringIntoViewRequester() }
    val several = plan.offer.several
    MembersSection(plan.notes(tr), Modifier.bringIntoViewRequester(notes)) {
        val places = plan.offer.places.filter { it.bots.isNotEmpty() }
        if (places.isEmpty()) row { Text(tr("No bots yet. Create a bot first."), style = Type.subheadline, color = Palette.secondary) }
        for (place in places) {
            if (several) heading {
                CandidatesHeading(place.computer.name, place.cloud,
                    fill(tr("Asked once {computer} is back"), "computer" to place.computer.name), away = !place.online)
            }
            for (choice in place.bots) {
                val bar = plan.bars[choice.key]?.words(tr)
                val said = listOfNotNull(choice.face.name, place.computer.name.takeIf { several }, bar).joinToString(", ")
                choiceRow(choice.face, said, picked = plan.choices.any { it.key == choice.key }, barred = bar != null) {
                    if (bar == null) toggle(choice.key) else scope.launch { notes.bringIntoView() }
                }
            }
        }
    }
}

/** A bot to pick, ticked once it is; [said] is what a screen reader says of it. */
private fun CardRows.choiceRow(bot: Bot, said: String, picked: Boolean, barred: Boolean, press: () -> Unit) = row(press) {
    Box(Modifier.semantics { contentDescription = said; selected = picked }.alpha(if (barred) 0.4f else 1f)) {
        MemberRow(bot, emptyList()) {
            Crossfade(picked, animationSpec = Motion.fade(), label = "Picked") { on ->
                Symbol(if (on) "checkmark.circle.fill" else "circle", size = 20.dp, tint = if (on) Palette.accent else Palette.tertiary)
            }
        }
    }
}
