package com.codync.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import com.codync.android.design.Space
import com.codync.android.design.tr

// What the drawer's two lists share (iOS `DrawerHeader`).

/** The search of a list in the drawer: it has the whole screen, and ends with Back or with the list. */
@Stable internal class DrawerSearch {
    var isOpen by mutableStateOf(false)
        private set
    var query by mutableStateOf("")

    fun open() { isOpen = true }

    fun close() {
        isOpen = false
        query = ""
    }
}

@Composable internal fun rememberDrawerSearch(drawer: Drawer, list: DrawerList): DrawerSearch {
    val search = remember { DrawerSearch() }
    val shown = drawer.shows(list)
    LaunchedEffect(search.isOpen) { drawer.fill(search.isOpen) }
    LaunchedEffect(shown) { if (!shown) search.close() }
    if (search.isOpen) BackHandler(onBack = search::close)
    return search
}

/**
 * The bar over a list: the account, the [title] over how the computers it lists ([shown]) are connected, then the list's [buttons]; while
 * its [search] is open the field, which says [prompt].
 */
@Composable internal fun DrawerHeader(app: AccountContext, account: () -> Unit, title: String, shown: List<AppState>, search: DrawerSearch, prompt: String,
    buttons: @Composable RowScope.() -> Unit) {
    val summary = connectionSummary(shown)
    BoxWithConstraints(Modifier.statusBarsPadding()) {
        // On a narrow phone the buttons stand closer, for the title's sake.
        val between = if (maxWidth < Drawer.WIDTH) Space.s4 else Space.s8
        ListHeader({ AccountSwitcherButton(app, account, tight = maxWidth < Drawer.TIGHT) }, tr(title), TitleLine.Words(summary.filled(tr(summary.template))),
            search.isOpen, search.query, { search.query = it }, search::close, prompt = prompt, between = between, end = Space.s8, actions = buttons)
    }
}
