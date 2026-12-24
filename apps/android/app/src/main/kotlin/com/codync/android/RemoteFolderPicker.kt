package com.codync.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.fill
import com.codync.android.core.folderName
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException

/**
 * A new thread's folder on another computer (iOS `FolderPicker`'s remote folders and `RemoteFolderPage`): the folders
 * the bot was given there, then the folders inside one, each read from that computer ([browse], `remoteBrowse`, only
 * inside what it lets the bot see). [header] is the computer row on top; Use this folder takes the one open ([pick]).
 */
@Composable internal fun RemoteFolderPicker(computer: String, online: Boolean, browse: suspend (String?) -> List<String>, header: @Composable () -> Unit,
    pick: (String) -> Unit) {
    val dismiss = LocalDismissModal.current
    // The folders opened, deepest last; empty at the folders the bot was given.
    var trail by remember(computer) { mutableStateOf(emptyList<String>()) }
    var folders by remember(computer) { mutableStateOf<List<String>?>(null) }
    var error by remember(computer) { mutableStateOf<String?>(null) }
    var filter by remember(computer) { mutableStateOf("") }
    val at = trail.lastOrNull()
    val load by rememberUpdatedState(browse)
    BackHandler(trail.isNotEmpty()) { trail = trail.dropLast(1) }
    LaunchedEffect(computer, at, online) {
        folders = null
        error = null
        filter = ""
        try { folders = load(at) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message ?: "Couldn't open this folder." }
    }
    Column(Modifier.fillMaxSize()) {
        ModalHeader("Choose workspace")
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = Space.s20), verticalArrangement = Arrangement.spacedBy(Space.s16)) {
            Text(tr("Your bot will work in this folder."), style = Type.subheadline, color = Palette.secondary)
            header()
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconButton("Parent folder", "chevron.left", enabled = trail.isNotEmpty()) { trail = trail.dropLast(1) }
                Text(at?.let { "$computer:$it" } ?: fill(tr("Folders on {computer}"), "computer" to computer),
                    Modifier.weight(1f).horizontalScroll(rememberScrollState()), style = Type.caption, color = Palette.secondary, maxLines = 1)
            }
            val shown = folders?.filter { filter.isEmpty() || folderName(it).contains(filter, ignoreCase = true) }
            if (!folders.isNullOrEmpty()) SearchField(filter, { filter = it }, prompt = "Filter this folder")
            when {
                error != null -> Text(tr(error.orEmpty()), style = Type.subheadline, color = Palette.danger)
                shown == null -> Box(Modifier.fillMaxWidth().padding(Space.s24), contentAlignment = Alignment.Center) { Spinner(20.dp) }
                shown.isEmpty() -> Text(tr(when {
                    !folders.isNullOrEmpty() -> "No matching folders."
                    at == null -> "No folders on this computer yet."
                    else -> "No subfolders. You can use this folder."
                }), Modifier.fillMaxWidth().padding(vertical = Space.s24), style = Type.subheadline, color = Palette.secondary)
                // One card, as the iPhone's list section; a granted folder shows its path under its name.
                else -> Column(Modifier.fillMaxWidth().background(Palette.surface, RoundedCornerShape(Radius.l)).padding(Space.s4)) {
                    shown.forEach { path ->
                        Row(Modifier.fillMaxWidth().plainButton { trail = trail + path }.padding(Space.s12), verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
                            Symbol("folder", size = 18.dp, tint = Palette.secondary)
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
                                Text(folderName(path), style = Type.body, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                if (at == null) Text(path, style = Type.caption, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                            }
                            Symbol("chevron.right", size = 12.dp, tint = Palette.tertiary)
                        }
                    }
                }
            }
            Spacer(Modifier.height(Space.s12))
        }
        Row(Modifier.fillMaxWidth().background(Palette.surface).padding(Space.s20), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
                Text(tr("Current folder"), style = Type.caption, color = Palette.secondary)
                Text(at?.let { "$computer:$it" } ?: tr("Choose a folder"), style = Type.caption, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            }
            SecondaryButton("Cancel") { dismiss() }
            PrimaryButton("Use this folder", enabled = at != null && online) { at?.let(pick) }
        }
    }
}
