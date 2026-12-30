package com.codync.android.design

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import com.kyant.shapes.Capsule

private val BOX_HEIGHT = 48.dp

/** What a [SearchBox] takes over what it stands on: its height, and what is free under it. */
val SEARCH_ROOM = BOX_HEIGHT + Space.s8

/**
 * A page's search on glass at its bottom, where a chat has its message box (iOS `SearchBox`): chrome of a [GlassStage]. The
 * button at its end leaves the search ([close]), and so does Back.
 */
@Composable fun SearchBox(text: String, onChange: (String) -> Unit, close: () -> Unit) {
    val name = tr("Search")
    val field = remember { FocusRequester() }
    val focus = LocalFocusManager.current
    var typing by remember { mutableStateOf(false) }
    val open = typing || text.isNotEmpty()
    val keyboard = keyboardUp()
    val shown = LocalTabShown.current
    // A keyboard put away ends the typing, as on the iPhone, and so does another tab in front of this one.
    LaunchedEffect(keyboard, shown) { if (typing && !(keyboard && shown)) focus.clearFocus() }
    val leave = { focus.clearFocus(); close() }
    BackHandler(shown && open, leave)
    Row(Modifier.padding(horizontal = Space.s16).padding(bottom = Space.s8).fillMaxWidth().heightIn(min = BOX_HEIGHT).glass(Capsule())
        .pointerInput(Unit) { detectTapGestures { field.requestFocus() } }.padding(start = Space.s16, end = Space.s6),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Symbol("magnifyingglass", size = 20.dp, tint = Palette.secondary)
        PlainTextField(text, onChange, Modifier.weight(1f).focusRequester(field).onFocusChanged { typing = it.isFocused }
            .semantics { contentDescription = name }, "Search", singleLine = true,
            keyboard = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Search),
            actions = KeyboardActions(onSearch = { focus.clearFocus() }))
        AnimatedVisibility(open, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
            IconButton("Close search", "xmark", Modifier.size(34.dp), action = leave)
        }
    }
}

/** Whether a keyboard covers the end of the window. */
@Composable fun keyboardUp(): Boolean {
    val keyboard = WindowInsets.ime
    val density = LocalDensity.current
    val up by remember(keyboard, density) { derivedStateOf { keyboard.getBottom(density) > 0 } }
    return up
}
