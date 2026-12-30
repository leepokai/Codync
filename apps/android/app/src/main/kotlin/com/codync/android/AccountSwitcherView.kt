package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import com.codync.android.core.CloudComputer
import com.codync.android.core.fill
import com.codync.android.design.*
import com.kyant.shapes.Capsule

/** A page of the Account sheet, its own first. [screen]: what it counts as. */
internal enum class AccountPage(val screen: AnalyticsScreen) {
    Account(AnalyticsScreen.Account),
    Settings(AnalyticsScreen.Settings),
    Computers(AnalyticsScreen.Computers),
    State(AnalyticsScreen.State),
    Usage(AnalyticsScreen.Usage),
}

/** The Account sheet at [pages], the last in front; [go] pushes another over it or goes back. [pair] and [ask] open sheets of their own. */
@Composable internal fun AccountSheet(app: AccountContext, states: List<AppState>, accounts: AccountStore, pages: List<AccountPage>, go: (List<AccountPage>) -> Unit,
    pair: () -> Unit, ask: (CloudComputer) -> Unit) {
    val back = { go(pages.dropLast(1)) }
    NavStack(pages, key = { it }, pop = back) { page ->
        AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(page.screen))
        // Only the page in front opens another: a second tap while that one slides in adds nothing.
        val open = { next: AccountPage -> if (page == pages.last()) go(pages + next) }
        when (page) {
            AccountPage.Account -> AccountSwitcherView(app, accounts, open, pair)
            AccountPage.Settings -> Column {
                PageHeader("Settings", back)
                // A bot's reply coming in changes nothing there.
                SettingsView(app, rememberUnchanged(states.map(AppState::withoutRows)), accounts, open)
            }
            AccountPage.Computers -> ComputersView(app, states, accounts, pair, ask, back)
            AccountPage.State -> StateScreen(app, states.firstOrNull { it.computer.id == app.currentComputerId }?.usage, accounts, back)
            AccountPage.Usage -> UsagePage(app, states, accounts, back)
        }
    }
}

/** The Account sheet's first page: the ways to Settings and Computers, who you're signed in as, and the other accounts on this phone. */
@Composable internal fun AccountSwitcherView(state: AccountContext, store: AccountStore, open: (AccountPage) -> Unit, pair: () -> Unit) {
    val account = state.account
    val current = account.current
    val busy = "session" in state.busy
    var confirmSignOut by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    var addingAccount by remember { mutableStateOf(false) }
    LaunchedEffect(account.userId) { addingAccount = false }
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        val signingIn = tr("Signing in")
        ModalHeader("Account") { if (busy) ThinkingOrb(ThinkingOrbState.Connecting, 20.dp, modifier = Modifier.semantics { contentDescription = signingIn }) }
        CardForm(Modifier.weight(1f)) {
            CardSection {
                row({ open(AccountPage.Settings) }) { RowLabel("Settings", "gearshape.fill", chevron = true) }
                row({ open(AccountPage.Computers) }) { RowLabel("Computers", "desktopcomputer", chevron = true) }
                row(pair) { RowLabel("Scan a computer's code", "qrcode.viewfinder", chevron = true) }
            }
            // The big picture: your face and address when signed in, both login options when not.
            Column(Modifier.fillMaxWidth().padding(vertical = Space.s8), horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(if (current != null) Space.s10 else Space.s16)) {
                if (current != null) {
                    AccountAvatar(current.avatar, current.address, 76.dp)
                    Text(current.title, style = Type.subheadline.medium, color = Palette.text, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                } else {
                    Box(Modifier.size(76.dp).clip(Capsule()).background(Palette.bubbleAgent).clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
                        Symbol("person.fill", size = 34.dp, tint = Palette.tertiary)
                    }
                    if (account.configured) SignInButtons(state, store)
                    else IconLabel("QR pairing only in this build", "qrcode", Palette.secondary)
                }
            }
            if (current != null && (account.multiple || account.accounts.size > 1)) {
                Switcher(state, store, busy) { addingAccount = !addingAccount }
                AnimatedVisibility(addingAccount, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
                    exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) { SignInButtons(state, store) }
            }
            if (current != null) CardSection {
                row {
                    RowLabel("Sign out", "rectangle.portrait.and.arrow.right", Palette.danger,
                        modifier = Modifier.plainButton(enabled = !busy) { confirmSignOut = true })
                }
                row {
                    RowLabel("Delete account", "trash", Palette.danger, modifier = Modifier.plainButton(enabled = !busy) { confirmDelete = true })
                }
            }
            account.error?.let { IconLabel(it, "exclamationmark.triangle.fill", Palette.danger) }
        }
    }
    ConfirmationDialog(current?.let { fill(tr("Sign out of {name}?"), "name" to it.title) } ?: "Sign out of this account?", confirmSignOut, { confirmSignOut = false },
        "This phone stops getting the account's notifications and keeps its computers, so signing back in needs no scan. To take it off them, use Start over in Settings instead.") {
        listOf(DialogAction("Sign out", destructive = true, action = store::signOut))
    }
    ConfirmationDialog("Delete your Codync account?", confirmDelete, { confirmDelete = false },
        "Your account, its list of computers and every device's access through it are deleted. Your computers keep their bots and chats. This can't be undone.") {
        listOf(DialogAction("Delete account", destructive = true, action = store::deleteAccount))
    }
}

/** Every account on this phone as a face; tap one to switch, + to add another. */
@Composable private fun Switcher(state: AccountContext, store: AccountStore, busy: Boolean, add: () -> Unit) {
    val addAccount = tr("Add account")
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = Space.s4),
        horizontalArrangement = Arrangement.spacedBy(Space.s14, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) {
        for (item in state.account.accounts) {
            val current = item.userId == state.account.userId
            val title = item.title
            Box(Modifier.clip(Capsule()).border(2.dp, if (current) Palette.accent else Color.Transparent, Capsule())
                .plainButton(enabled = !busy && !current) { store.switchAccount(item) }
                .semantics { contentDescription = title; selected = current }.padding(Space.s4)) {
                AccountAvatar(item.avatar, item.address, 44.dp)
            }
        }
        if (state.account.multiple) Box(Modifier.size(50.dp).clip(Capsule()).background(Palette.bubbleAgent).plainButton(enabled = !busy, action = add)
            .semantics { contentDescription = addAccount }, contentAlignment = Alignment.Center) {
            Symbol("plus", size = 20.dp, tint = Palette.secondary)
        }
    }
}

/** The account's photo; its first letter on a tinted circle until (or unless) the photo loads. */
@Composable internal fun AccountAvatar(url: String?, address: String?, size: Dp) {
    Box(Modifier.size(size).clip(Capsule()).background(Palette.bubbleUser).clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
        val letter = address?.firstOrNull()
        if (letter != null) Text(letter.uppercase(), style = Type.system(size.value * 0.42f, FontWeight.SemiBold), color = Palette.text)
        else Symbol("person.fill", size = size * 0.5f, tint = Palette.tertiary)
        if (url != null) AsyncImage(url, null, imageLoader = LocalNetworkImages.current, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
    }
}

/** The account face of the roster's top bar. */
@Composable internal fun AccountAvatar(state: AccountContext, size: Dp) {
    val current = state.account.current
    if (!state.account.ready || "session" in state.busy) {
        Box(Modifier.size(size), contentAlignment = Alignment.Center) { ThinkingOrb(size = size * 0.6f) }
    } else AccountAvatar(current?.avatar, current?.address, size)
}
