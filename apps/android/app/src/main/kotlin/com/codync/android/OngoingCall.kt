package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import com.codync.android.core.VoicePhase
import com.codync.android.design.*

/** The voice call this phone is on, with a bot of [state]'s computer (iOS `Call`). It goes on whatever page the user turns to. */
internal data class OngoingCall(val voice: VoiceCallViewState, val state: AppState, val store: AppStore) {
    val isSpeaking: Boolean get() = voice.state.phase == VoicePhase.Speaking

    fun isWith(chat: ShownChat?): Boolean = ShownChat(state.computer.id, voice.botId).sameBot(chat)
}

/** The call under way, for every page of the tabs (iOS `AccountStore.call`). How loud it is changes all the time: read it where that shows. */
internal val LocalCall = staticCompositionLocalOf<State<OngoingCall?>> { mutableStateOf(null) }

/** The call one of the computers in [states] is on. */
@Composable internal fun rememberOngoingCall(states: List<AppState>, accounts: AccountStore): State<OngoingCall?> {
    val latest by rememberUpdatedState(states)
    return remember(accounts) { derivedStateOf {
        latest.firstNotNullOfOrNull { state ->
            val voice = state.voice
            val store = if (voice == null) null else accounts.store(state.computer.id)
            if (voice == null || store == null) null else OngoingCall(voice, state.withoutRows(), store)
        }
    } }
}

/**
 * The place of the bar of the call under way, empty without one (iOS `CallBarSlot`): floating over a conversation's top, which stays readable
 * and usable under it, and taking its own room on any other page. [chat]: the one the page is.
 */
@Composable internal fun CallBarSlot(modifier: Modifier = Modifier, chat: ShownChat? = null) {
    val call by LocalCall.current
    val shown = lastOf(call)
    AnimatedVisibility(call != null, modifier, fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize, clip = false),
        fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize, clip = false)) {
        if (shown != null) CallBar(shown, openChat = { shown.store.openBot(shown.voice.botId) }.takeUnless { shown.isWith(chat) })
    }
    // Its tab stays alive behind another one, where nobody sees the bar.
    val left = call?.takeUnless { it.isWith(chat) }?.voice?.id?.takeIf { LocalTabShown.current }
    LaunchedEffect(left) { if (left != null) shown?.store?.callLeftChat() }
}
