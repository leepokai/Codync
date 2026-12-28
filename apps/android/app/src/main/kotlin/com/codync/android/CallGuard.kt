package com.codync.android

import android.os.SystemClock
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect

/** What the one button at the end of a message box's row does; [replaced]: what it is to a Call that takes its place. */
internal enum class ComposerButton(val replaced: CallReplaced?) {
    Interrupt(CallReplaced.Interrupt), Stop(CallReplaced.Stop), Call(null), Send(CallReplaced.Send)
}

/**
 * Keeps a press meant for the button that was there from starting a call (iOS `CallGuard`). One button is Stop, Send and
 * Call in turn, so a press lands on Call when a reply ends just before it. A call starts only from a press that began on
 * Call, once Call has been there for [QUIET_MS]. A press without a beginning, as TalkBack's, counts from when it acts.
 */
internal class CallGuard(private val clock: () -> Long = SystemClock::uptimeMillis, private val capture: (AnalyticsEvent) -> Unit = Analytics::capture) {
    private var shown: ComposerButton? = null
    /** What Call took the place of, and until when it takes no press; null when the box opened with it. */
    private var replaced: CallReplaced? = null
    private var quietUntil: Long? = null
    /** The press under way: whether it began on Call, past the quiet time; null between presses. */
    private var isForCall: Boolean? = null

    /** The button on screen now. */
    fun shows(button: ComposerButton) {
        val before = shown?.replaced
        if (button == ComposerButton.Call && before != null) {
            replaced = before
            quietUntil = clock() + QUIET_MS
        }
        shown = button
    }

    fun pressBegan() { isForCall = takesPress() }

    /** The press is over, whether it acted or not. */
    fun pressEnded() { isForCall = null }

    /** A press on Call acts: whether it starts the call. One that doesn't starts the quiet time again, for taps in a row. */
    fun startsCall(): Boolean {
        if (isForCall ?: takesPress()) return true
        quietUntil = clock() + QUIET_MS
        replaced?.let { capture(AnalyticsEvent.CallPressIgnored(it)) }
        return false
    }

    private fun takesPress() = shown == ComposerButton.Call && quietUntil.let { it == null || clock() >= it }

    companion object {
        /**
         * How long Call takes no press after it took another button's place: about what a person needs to see that the
         * button changed and hold back a finger already on its way (iOS `CallGuard.quiet`, desktop `CALL_QUIET_MS`).
         */
        const val QUIET_MS = 500L
    }
}

/** Tells this guard which [button] shows and when each press on it, from its [presses], begins and ends. */
@Composable internal fun CallGuard.Watch(button: ComposerButton, presses: InteractionSource) {
    SideEffect { shows(button) }
    // The button acts on a touch before its end arrives here.
    LaunchedEffect(this, presses) {
        presses.interactions.collect {
            when (it) {
                is PressInteraction.Press -> pressBegan()
                is PressInteraction.Release, is PressInteraction.Cancel -> pressEnded()
            }
        }
    }
}
