package com.codync.android

import androidx.compose.runtime.Composable
import com.codync.android.core.AgentBackend
import com.codync.android.core.Login
import com.codync.android.core.LoginSeat
import com.codync.android.core.loginSeats
import com.codync.android.design.*

/** [agents] as the Agent menus list them, one row per login (an agent that can't run says why: [AgentBackend.pickerName]), in the app's language. */
@Composable internal fun pickerSeats(agents: List<AgentBackend>, on: Login, logins: ((AgentBackend) -> List<String?>?)? = null): List<LoginSeat> =
    agents.map { if (it.available) it else it.copy(name = tr(it.pickerName)) }.loginSeats(on, tr("Default login profile"), tr("New login profile"), logins)

/** The logins a chat's box can switch to (iOS `BotStore.readySeats`, the desktop's `readySeats`): the installed agents and the one [on]. */
@Composable internal fun readySeats(state: AppState, on: Login): List<LoginSeat> =
    pickerSeats(agentBackends(state).filter { it.available || it.id == on.backend }, on)

/** [login] as the Agent pickers name it, listed or not. */
@Composable internal fun seatOf(state: AppState, login: Login): LoginSeat =
    pickerSeats(agentBackends(state).filter { it.id == login.backend }, login) { listOf(login.loginProfile) }.firstOrNull()
        ?: LoginSeat(login, backendName(state, login.backend))

/** The agent the user names by its command. */
@Composable internal fun customSeat(): LoginSeat = LoginSeat(Login("custom"), tr("Custom command"))
