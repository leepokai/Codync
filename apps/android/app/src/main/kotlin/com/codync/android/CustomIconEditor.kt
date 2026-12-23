package com.codync.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.ui.Alignment
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*

@Composable internal fun CustomIconEditor(target: String, state: AppState, store: AppStore) {
    if (state.hello?.containsKey("icons") != true) return
    var needsSignIn by remember { mutableStateOf(false) }
    val accounts = LocalAccounts.current
    val account = accounts?.state?.collectAsState()?.value
    val requireAccount: (() -> Unit) -> Unit = { action -> if (account?.account?.userId != null) action() else needsSignIn = true }
    var url by remember(target) { mutableStateOf("") }
    var showURL by remember(target) { mutableStateOf(false) }
    val icon = state.icons[target]
    val busy = "icon:$target" in state.busy
    val enabled = !busy && account?.account?.ready == true && "session" !in account.busy && state.actualConnection is LinkState.Ready
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let { requireAccount { store.setIcon(target, file = it) } }
    }
    ConfirmationDialog("Sign in required", needsSignIn, { needsSignIn = false }, message = "Sign in to use custom images.") {
        listOf(
            DialogAction("Continue with Apple") { accounts?.signIn(SignInProvider.Apple) },
            DialogAction("Continue with Google") { accounts?.signIn(SignInProvider.Google) },
            DialogAction("Continue with GitHub") { accounts?.signIn(SignInProvider.GitHub) },
        )
    }
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s12)) {
        Text(tr("Custom icon"), style = Type.subheadline.semibold, color = Palette.text)
        Row(horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
            if (icon != null) StaticCustomIcon(icon.dataUrl, icon.tinted, 40.dp)
            SecondaryButton("Upload image", enabled = enabled) { requireAccount { picker.launch(arrayOf("image/png", "image/jpeg", "image/webp", "image/svg+xml")) } }
            if (busy) ThinkingOrb(size = 18.dp)
        }
        if (icon != null) SecondaryButton("Use default", enabled = enabled) { store.setIcon(target, remove = true) }
        SecondaryButton("Paste URL", enabled = enabled) { requireAccount { showURL = !showURL } }
        AnimatedVisibility(showURL, enter = fadeIn(), exit = fadeOut()) {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s6)) {
                Text(tr("Image URL"), style = Type.caption, color = Palette.secondary)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                    Box(Modifier.weight(1f)) { FieldBox(url, { if (enabled) url = it }, "https://…", capitalize = false) }
                    IconButton("Use URL", "arrow.up", enabled = enabled && url.isNotBlank()) { requireAccount { store.setIcon(target, url = url.trim()) } }
                }
            }
        }
        if (icon != null) SwitchRow("Tint icon", isOn = icon.tinted, onChange = { store.setIcon(target, tinted = it) }, enabled = enabled)
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(tr("PNG, JPEG, WebP up to 5 MiB; SVG up to 256 KiB."), style = Type.caption, color = Palette.secondary, textAlign = TextAlign.Center)
            Text(tr("Saved immediately. Custom images stay still."), style = Type.caption, color = Palette.secondary, textAlign = TextAlign.Center)
        }
        if (state.error != null) Text(tr(state.error), style = Type.caption, color = Palette.danger)
    }
}
