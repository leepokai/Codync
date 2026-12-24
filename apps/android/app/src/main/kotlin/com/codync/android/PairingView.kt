package com.codync.android

import android.content.ClipData
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.codync.android.core.fill
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.net.Inet4Address
import java.net.NetworkInterface

private enum class Step { Install, Scan }
private enum class ComputerOS { Mac, Linux }

/**
 * Pair with a computer running codync-host, one thing per page: install it, then scan its code
 * (iOS `PairingView`). In a sheet it has a close button and closes once paired. [startCloud] is the first run's other way,
 * on the install page: New cloud computer (null while Codync Cloud isn't open to this account, and when pairing another
 * computer later: Computers has the Codync Cloud card).
 */
@Composable internal fun PairingView(state: AccountContext, store: AccountStore, inModal: Boolean = false, onSkip: () -> Unit = {},
    onContinue: () -> Unit = {}, startCloud: (() -> Unit)? = null, leading: @Composable RowScope.() -> Unit = {}) {
    var step by rememberSaveable { mutableStateOf(Step.Install) }
    var os by rememberSaveable { mutableStateOf(ComputerOS.Mac) }
    val dismiss = LocalDismissModal.current
    // In a sheet it's the Pairing screen (reported where it opens); otherwise first-run steps.
    if (!inModal) AnalyticsOnAppear(AnalyticsEvent.OnboardingStepViewed(if (step == Step.Install) OnboardingStep.Install else OnboardingStep.Scan))
    BackHandler(step == Step.Scan) { step = Step.Install }
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ScreenHeader({ if (step == Step.Scan) BackButton { step = Step.Install } else leading() }, {
            val label = fill(tr("Step {count} of {total}"), "count" to if (step == Step.Install) "1" else "2", "total" to "2")
            Row(Modifier.semantics(mergeDescendants = true) { contentDescription = label },
                horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                Box(Modifier.size(18.dp, 4.dp).clip(Capsule()).background(Palette.text))
                Box(Modifier.size(18.dp, 4.dp).clip(Capsule()).background(if (step == Step.Scan) Palette.text else Palette.accentDim))
            }
        }) { if (inModal) IconButton("Close", "xmark", action = dismiss) }
        AnimatedContent(step, Modifier.weight(1f), transitionSpec = {
            val forward = targetState == Step.Scan
            (slideInHorizontally(Motion.spring(0.45f)) { if (forward) it else -it } + fadeIn(Motion.spring(0.45f))) togetherWith
                (slideOutHorizontally(Motion.spring(0.45f)) { if (forward) -it else it } + fadeOut(Motion.spring(0.45f)))
        }, label = "Pairing step") { shown ->
            when (shown) {
                Step.Install -> InstallPage(os, { os = it }, state.account.current?.address, startCloud) {
                    onContinue(); step = Step.Scan
                }
                Step.Scan -> ScanPage(state, store, os) { if (inModal) dismiss() }
            }
        }
        AnimatedVisibility(step == Step.Scan, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
            SkipSetupButton { if (inModal) dismiss() else onSkip() }
        }
    }
}

/** Past the setup pages without a computer, at the foot of the page (iOS `SkipSetupButton`). */
@Composable internal fun SkipSetupButton(action: () -> Unit) =
    Box(Modifier.padding(horizontal = Space.s24).padding(bottom = Space.s12)) { WideButton("Skip", primary = false, action = action) }

// MARK: - Install

@Composable private fun InstallPage(os: ComputerOS, choose: (ComputerOS) -> Unit, email: String?, startCloud: (() -> Unit)?, next: () -> Unit) {
    val (linkCopied, copyLink) = rememberCopy(WEBSITE_LINK, OutboundLink.InstallLink)
    Column(Modifier.fillMaxSize()) {
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = Space.s24).padding(bottom = Space.s16),
            verticalArrangement = Arrangement.spacedBy(Space.s24)) {
            // A bot on the computer's screen: that's where it lives.
            Box(Modifier.fillMaxWidth().padding(top = Space.s8), contentAlignment = Alignment.Center) {
                Laptop(Modifier.size(176.dp, 116.dp), Palette.tertiary)
                Box(Modifier.offset(y = (-8).dp)) { CharacterAvatar("blob", "blue", 52.dp, "working") }
            }
            Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
                Text(tr("Install Codync\non your computer"), style = PAGE_TITLE, color = Palette.text)
                Text(tr("Your bots run there. This phone is how you talk to them."), style = Type.body, color = Palette.secondary)
            }
            if (startCloud != null) StartCloudButton(startCloud)
            Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
                Hint("Open the website on your computer to download Codync")
                SecondaryButton(copyLink, Modifier.fillMaxWidth()) {
                    Crossfade(linkCopied, animationSpec = Motion.morph(), label = "Copy link") { done ->
                        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(Space.s8, Alignment.CenterHorizontally), Alignment.CenterVertically) {
                            Symbol(if (done) "checkmark" else "doc.on.doc", size = 18.dp, tint = Palette.text)
                            Text(tr(if (done) "Copied" else "Copy website link"), style = Type.headline)
                        }
                    }
                }
                // The same account is what lets this phone find the computer afterwards.
                if (email != null) Text(tr("Sign in there with {email} and add it to your account, and it shows up here.").replace("{email}", email),
                    style = Type.subheadline, color = Palette.secondary)
            }
            SegmentedChoice(os, listOf(ComputerOS.Mac to "Mac", ComputerOS.Linux to "Linux"), choose)
            // Copied here, pasted on the computer (a message to yourself, a shared clipboard).
            Crossfade(os, animationSpec = Motion.fade(), label = "Install steps") { shown ->
                Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
                    if (shown == ComputerOS.Mac) {
                        Hint("Install with Homebrew")
                        // interface-text-ok: a command to copy
                        CommandBlock("brew install --cask leepokai/codync/codync", records = OutboundLink.InstallCommand)
                        Hint("or download the Mac app")
                        CommandBlock("https://github.com/leepokai/Codync/releases/latest/download/codync-macos.dmg", records = OutboundLink.InstallCommand)
                    } else {
                        Hint("Run the installer")
                        // interface-text-ok: a command to copy
                        CommandBlock("curl -fsSL https://raw.githubusercontent.com/leepokai/Codync/main/packaging/install.sh | sh\ncodync-host install", records = OutboundLink.InstallCommand)
                        Hint("or install with Homebrew")
                        // interface-text-ok: a command to copy
                        CommandBlock("brew install leepokai/codync/codync-host\ncodync-host install", records = OutboundLink.InstallCommand)
                    }
                    Text(tr(if (shown == ComputerOS.Mac) "Open Codync and it sets up the host on its own."
                        else "codync-host install keeps it running in the background."), style = Type.subheadline, color = Palette.secondary)
                }
            }
            DemoButton()
        }
        Box(Modifier.padding(horizontal = Space.s24).padding(bottom = Space.s12)) { WideButton("Continue", action = next) }
    }
}

/** SF Symbols' `laptopcomputer` at its ultralight weight: a hairline screen over a thin base. */
@Composable private fun Laptop(modifier: Modifier, color: Color) {
    Canvas(modifier) {
        val line = 2.5.dp.toPx()
        val base = 7.dp.toPx()
        val inset = size.width * 0.11f
        val screen = Size(size.width - 2 * inset, size.height - base - 2.dp.toPx())
        drawRoundRect(color, Offset(inset + line / 2, line / 2), Size(screen.width - line, screen.height - line),
            CornerRadius(12.dp.toPx()), style = Stroke(line))
        val top = size.height - base
        drawRoundRect(color, Offset(0f, top), Size(size.width, base), CornerRadius(base / 2))
    }
}

/** A small label above a `CommandBlock`. */
@Composable private fun Hint(text: String) = Text(tr(text), style = Type.footnote, color = Palette.secondary)

/** Whether [text] was just copied, and what copies it; copying counts as opening [records]. */
@Composable private fun rememberCopy(text: String, records: OutboundLink?): Pair<Boolean, () -> Unit> {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    var copied by remember { mutableStateOf(false) }
    val copy: () -> Unit = {
        scope.launch {
            clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("Command", text)))
            records?.let { Analytics.capture(AnalyticsEvent.LinkOpened(it)) }
            copied = true; delay(1500); copied = false
        }
    }
    return copied to copy
}

/** A terminal command or link with a copy button; copying it counts as opening `records`. */
@Composable private fun CommandBlock(command: String, records: OutboundLink? = null) {
    val (copied, copy) = rememberCopy(command, records)
    Row(Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.m)).background(Palette.codeBackground).padding(start = Space.s14, end = Space.s4, top = Space.s4, bottom = Space.s4),
        verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        SelectionContainer(Modifier.weight(1f).padding(vertical = Space.s6)) {
            Text(command, style = Type.footnote.monospaced, color = Palette.text)
        }
        Crossfade(copied, animationSpec = Motion.morph(), label = "Copy") { done ->
            IconButton(if (done) "Copied" else "Copy", if (done) "checkmark" else "doc.on.doc", action = copy)
        }
    }
}

// MARK: - Scan

@Composable private fun ScanPage(state: AccountContext, store: AccountStore, os: ComputerOS, paired: () -> Unit) {
    val uri = LocalUriHandler.current
    var pasted by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    // Bumped after a failed pair so the scanner starts looking again.
    var attempt by remember { mutableIntStateOf(0) }
    var started by remember { mutableStateOf(false) }
    val tailscale = rememberOnResume { tailscaleConnected() }
    fun pair(text: String) {
        if (state.pairing || text.isBlank()) return
        error = null; started = true
        store.pair(text.trim(), PairedVia.Qr)
    }
    // The store pairs in the background: its finish (and its error) belong to this page.
    LaunchedEffect(state.pairing, state.error) {
        if (!started || state.pairing) return@LaunchedEffect
        started = false
        val failure = state.error
        if (failure == null) { pasted = ""; paired() }
        else { error = failure; attempt++; store.clearError() }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Space.s24).padding(bottom = Space.s24),
        verticalArrangement = Arrangement.spacedBy(Space.s24)) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
            Text(tr("Scan the pairing code"), style = PAGE_TITLE, color = Palette.text)
            Text(tr(if (os == ComputerOS.Mac) "On your Mac, click Codync in the menu bar, then Pair phone. The same code pairs this phone."
                else "On your computer, run this in a terminal:"), style = Type.body, color = Palette.secondary)
            if (os == ComputerOS.Linux) CommandBlock("codync-host pair") // interface-text-ok: a command to copy
        }
        // The camera, right on the page: no extra sheet between the instruction and the scan.
        Box(Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedRectangle(Radius.xl))) {
            key(attempt) { QrViewfinder({ pair(it) }, Modifier.fillMaxSize()) { message -> if (message != null) error = message } }
            val dim by animateFloatAsState(if (state.pairing) 1f else 0f, Motion.fade(), label = "Pairing")
            if (dim > 0f) Column(Modifier.fillMaxSize().graphicsLayer { alpha = dim }.background(Palette.background)
                .padding(Space.s24), Arrangement.spacedBy(Space.s16, Alignment.CenterVertically), Alignment.CenterHorizontally) {
                Spinner(28.dp)
                // A computer in no account asks its user first: the same code on both says it's this phone.
                state.pairingCheck?.let { Text(tr(pairingCheckLine(it)), style = Type.callout.monospacedDigit, color = Palette.text,
                    textAlign = TextAlign.Center) }
            }
        }
        Row(Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.m)).background(Palette.surface).padding(start = Space.s14, end = Space.s4, top = Space.s4, bottom = Space.s4),
            verticalAlignment = Alignment.CenterVertically) {
            PlainTextField(pasted, { pasted = it }, Modifier.weight(1f), tr("Pairing link or code"), singleLine = true,
                style = Type.callout.monospaced, keyboard = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false,
                    imeAction = ImeAction.Go), actions = KeyboardActions(onGo = { pair(pasted) }))
            IconButton("Pair", "arrow.right", enabled = pasted.isNotEmpty() && !state.pairing) { pair(pasted) }
        }
        AnimatedVisibility(error != null, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s6)) {
                Text(tr(error.orEmpty()), style = Type.footnote, color = Palette.danger)
                // The usual cause: the phone has no road to the computer yet.
                if (state.pairingUnreachable) IconLabel(if (state.account.userId != null) "Check that this phone and the computer are on the same Wi-Fi or both on Tailscale, or that “Reach from anywhere” is on in Codync on the computer."
                    else "Check that this phone and the computer are on the same Wi-Fi or both on Tailscale.",
                    "wifi.exclamationmark", Palette.secondary)
                if (state.pairingUnreachable) IconLabel("Also check that the Wi-Fi isn't a guest network, and that no firewall on the computer blocks Codync.",
                    "lock.shield", Palette.secondary)
            }
        }
        // Signed in, account computers show up in Computers, where a tap asks one for access.
        if (state.account.configured && state.account.userId == null) SignInButtons(state, store)
        // How it connects is never a choice here: every paired computer gets every route.
        Column(verticalArrangement = Arrangement.spacedBy(Space.s8)) {
            IconLabel(pairingLine(pasted, BuildConfig.URL_SCHEME, state.account.userId != null), "lock.fill")
            if (tailscale) IconLabel("Tailscale is on: Codync connects over it directly.", "checkmark.circle.fill")
            else IconLabel("Use Tailscale? Direct and faster away from home.", "arrow.up.right",
                modifier = Modifier.plainButton { uri.open("https://tailscale.com/download", OutboundLink.Tailscale) })
        }
    }
}

/** `Label` in footnote type: the icon beside the first line. */
@Composable internal fun IconLabel(text: String, systemImage: String, color: Color = Palette.tertiary, modifier: Modifier = Modifier,
    style: TextStyle = Type.footnote) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        Symbol(systemImage, Modifier.padding(top = Space.s2), size = 16.dp, tint = color)
        Text(tr(text), style = style, color = color)
    }
}

internal val PAGE_TITLE = Type.title.semibold.copy(letterSpacing = (-0.5).sp)

/** The website: its first button downloads for whatever the computer runs. */
private const val WEBSITE_LINK = "https://www.codync.dev"

/** Tailscale gives every device an address in 100.64.0.0/10 on its VPN (`tun`) interface. */
private fun tailscaleConnected(): Boolean = try {
    NetworkInterface.getNetworkInterfaces()?.toList().orEmpty().any { network ->
        network.isUp && network.name.startsWith("tun") && network.inetAddresses.toList().any { address ->
            val bytes = (address as? Inet4Address)?.address
            bytes != null && bytes[0].toInt() and 0xFF == 100 && (bytes[1].toInt() and 0xFF) in 64..127
        }
    }
} catch (_: Exception) { false }
