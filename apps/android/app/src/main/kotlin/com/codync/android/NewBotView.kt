package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.codync.android.core.BotDraft
import com.codync.android.core.LinkState
import com.codync.android.design.*

/**
 * A new bot from its face and name (iOS `NewBotView`); the rest starts on the defaults and changes later in its Settings.
 * [computers] (ID, label) can take the bot; with more than one it can move to another before it's created ([choose]).
 */
@Composable fun NewBotView(state: AppState, store: AppStore, computers: List<Pair<String, String>> = emptyList(), choose: (String) -> Unit = {}) {
    var draft by remember { mutableStateOf(BotDraft()) }
    val online = state.actualConnection is LinkState.Ready
    val dismiss = LocalDismissModal.current
    // A new bot starts on an installed agent we know (again on another computer); the host turns on every connector and skill.
    LaunchedEffect(state.computer.id, state.hello) { draft = fillDefaults(draft, state) }
    val saving = "editor" in state.busy
    val create: () -> Unit = { store.saveBot(draft) { dismiss() } }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ModalHeader("New bot") {
            if (saving) Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) { Spinner() }
            else IconButton("Create", "checkmark", enabled = online, action = create)
        }
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(start = Space.s20, end = Space.s20, top = Space.s8, bottom = Space.s24),
            horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s24)) {
            CharacterAvatar(draft.avatarShape, draft.avatarColor, 96.dp)
            PlainTextField(draft.name, { draft = draft.copy(name = it) }, Modifier.fillMaxWidth().focusRequester(focus), "Name your bot", singleLine = true,
                style = Type.title2.semibold.copy(textAlign = TextAlign.Center),
                keyboard = KeyboardOptions(capitalization = KeyboardCapitalization.Words, imeAction = ImeAction.Done),
                actions = KeyboardActions(onDone = { if (online && !saving) create() }))
            AvatarPicker(draft.avatarShape, draft.avatarColor, { draft = draft.copy(avatarShape = it) }, { draft = draft.copy(avatarColor = it) })
            if (computers.size > 1) ValueRow("Computer") { ChoicePicker(state.computer.id, computers, choose, label = "Computer", verbatim = true) }
            if (!online) Text(tr(if (computers.size > 1) "Connect this computer to create the bot, or choose another computer."
                else "Connect this computer to create the bot."), style = Type.caption, color = Palette.warning)
            AnimatedVisibility(state.error != null, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
                Text(tr(state.error.orEmpty()), style = Type.footnote, color = Palette.danger)
            }
        }
    }
}

/** Picks an installed agent we know (a registry agent nobody chose is never the default). */
private fun fillDefaults(draft: BotDraft, state: AppState): BotDraft {
    val backends = backends(state)
    if (backends.any { it.text("id") == draft.backend && it.available }) return draft
    return backends.firstOrNull { it.available && it.curated }?.text("id")?.let { draft.copy(backend = it) } ?: draft
}
