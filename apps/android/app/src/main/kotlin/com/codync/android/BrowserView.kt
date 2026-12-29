package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import com.codync.android.core.*
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle

/** [BrowserView] in a sheet while [isPresented]. */
@Composable internal fun BrowserSheet(id: String, name: String, isPresented: Boolean, store: AppStore, dismiss: () -> Unit) =
    CodyncSheet(isPresented, dismiss) { BrowserView(id, name, store) }

/**
 * A bot's own browser (iOS `BrowserView`): the tab of chat or thread [id] as the bot works in it, and the user's touches and
 * keys in it once they take over. Closing it gives it back.
 */
@Composable internal fun BrowserView(id: String, name: String, store: AppStore, watching: Boolean = false) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.OwnBrowser))
    val state by store.state.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    val session = remember(id) { BrowserSession(id, store, scope) }
    val frame = session.frame
    val open = frame?.open == true
    // The event tells of a change before the next picture does.
    val control = state.openBrowser(id)?.control ?: frame?.control ?: "bot"
    val mine = !watching && open && control == "user"
    var keyboard by remember { mutableStateOf(false) }
    // In the background nobody looks; the user keeps the browser, and has it back in front.
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(session) { lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { session.watch() } }
    LaunchedEffect(mine) { if (!mine) keyboard = false }
    // Closing gives the browser back: the user has it (also before the first picture: opening the browser takes it over),
    // or asked for it and the computer hasn't answered yet.
    var givesBack by remember(id, control) { mutableStateOf(!watching && control == "user") }
    val givesBackNow by rememberUpdatedState(givesBack)
    DisposableEffect(id) { onDispose { if (givesBackNow) store.controlBrowser(id, take = false) } }
    Column(Modifier.fillMaxSize()) {
        ModalHeader("Browser") { if (open && !watching) IconButton("Close the browser", "power") { store.stopBrowser(id) } }
        BrowserBar(frame?.url.orEmpty(), mine, { keyboard = false }) { session.send(listOf(it)) }
        Box(Modifier.fillMaxWidth().weight(1f).padding(horizontal = Space.s12, vertical = Space.s8).clip(RoundedRectangle(Radius.m)).background(Palette.surface),
            contentAlignment = Alignment.Center) {
            when {
                open && session.picture != null -> BrowserCanvas(session, mine && frame.dialog == null, keyboard)
                frame?.open == false -> Text(tr("The browser is closed."), style = Type.callout, color = Palette.secondary)
                frame?.dialog == null -> Spinner(18.dp)
            }
            PageQuestion(frame?.dialog.takeIf { open }, mine) { session.send(listOf(it)) }
        }
        if (frame?.open != false) BrowserFooter(session, if (watching) null else BrowserState.controlNote(control, name, translator()), open, mine, keyboard, { keyboard = !keyboard }) {
            if (!mine) givesBack = true
            store.controlBrowser(id, take = !mine)
        }
    }
}

/** A page's picture with the screen viewer's touches and keyboard over it: taps click, a drag scrolls (or moves a picture that is
 *  zoomed in), a long press drags, a pinch zooms. */
@Composable private fun BrowserCanvas(session: BrowserSession, interactive: Boolean, keyboard: Boolean) {
    val (image, page) = session.picture ?: return
    val density = LocalDensity.current.density
    val control = remember(session) {
        lateinit var made: ScreenControl
        made = ScreenControl { event -> session.picture?.let { session.send(BrowserInput.of(event, it.second, made.viewport.scale)) } }
        made.mode = TouchMode.Direct
        made
    }
    var place by remember(control) { mutableStateOf(control.videoFrame) }
    SideEffect {
        control.interactive = interactive
        control.onChanged = { place = control.videoFrame }
    }
    LaunchedEffect(control, page) { control.setDisplay(page) }
    val said = tr("The page in the browser")
    Box(Modifier.fillMaxSize().clipToBounds().semantics { contentDescription = said }.testTag("browser-page")
        .onSizeChanged { control.setViewSize(ScreenSize(it.width / density.toDouble(), it.height / density.toDouble())) }
        .drawBehind {
            val (x, y, width, height) = place
            drawImage(image, dstOffset = IntOffset(x.dp.roundToPx(), y.dp.roundToPx()), dstSize = IntSize(width.dp.roundToPx(), height.dp.roundToPx()))
        }) {
        CanvasInput(control, keyboard)
    }
}

/** What went wrong, who has the browser, and the button that changes that; the keyboard's while the user has it. */
@Composable private fun BrowserFooter(session: BrowserSession, note: String?, open: Boolean, mine: Boolean, keyboard: Boolean,
    toggleKeyboard: () -> Unit, takeOver: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(start = Space.s16, end = Space.s16, bottom = Space.s8), Arrangement.spacedBy(Space.s8)) {
        (session.error ?: "The connection to the browser was lost. Trying again…".takeIf { session.lost })?.let {
            Text(tr(it), style = Type.footnote, color = Palette.danger)
        }
        if (note == null) return@Column
        Text(note, style = Type.footnote, color = Palette.secondary)
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(Space.s8), Alignment.CenterVertically) {
            if (mine) {
                IconButton(if (keyboard) "Hide keyboard" else "Keyboard", if (keyboard) "keyboard.chevron.compact.down" else "keyboard", action = toggleKeyboard)
                IconButton("Next field", "arrow.right.to.line") { session.send(listOf(BrowserInput.Key("Tab", shift = false))) }
            }
            Spacer(Modifier.weight(1f))
            PrimaryButton(if (mine) "Hand back" else "Take over", enabled = open, action = takeOver)
        }
    }
}

/** Where the tab is; an address to type and the ways around while the user has it. */
@Composable private fun BrowserBar(url: String, mine: Boolean, focused: () -> Unit, send: (BrowserInput) -> Unit) {
    // What the user types; null while the bar follows the page.
    var typed by remember { mutableStateOf<String?>(null) }
    val focus = LocalFocusManager.current
    Row(Modifier.fillMaxWidth().padding(horizontal = Space.s12), Arrangement.spacedBy(Space.s4), Alignment.CenterVertically) {
        IconButton("Back", "chevron.left", enabled = mine) { send(BrowserInput.Back) }
        IconButton("Forward", "chevron.right", enabled = mine) { send(BrowserInput.Forward) }
        IconButton("Refresh", "arrow.clockwise", enabled = mine) { send(BrowserInput.Reload) }
        Box(Modifier.weight(1f).heightIn(min = 36.dp).clip(Capsule()).background(Palette.surface).padding(horizontal = Space.s14), Alignment.CenterStart) {
            val said = tr("Web address")
            PlainTextField(typed ?: url, { typed = it }, Modifier.fillMaxWidth().semantics { contentDescription = said }
                .onFocusChanged { if (it.isFocused) { typed = url; focused() } else typed = null }, "Web address",
                singleLine = true, style = Type.subheadline, enabled = mine,
                keyboard = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
                actions = KeyboardActions(onGo = {
                    typed?.trim()?.takeIf { it.isNotEmpty() }?.let { send(BrowserInput.Go(it)) }
                    focus.clearFocus()
                }))
        }
    }
}

/** [question] over the page while there is one, fading in and out. */
@Composable private fun PageQuestion(question: BrowserFrame.Question?, mine: Boolean, send: (BrowserInput) -> Unit) {
    val last = lastOf(question)
    AnimatedVisibility(question != null, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
        last?.let { asked -> key(asked) { BrowserQuestion(asked, mine, send) } }
    }
}

/** A question the page put over itself, which its picture doesn't show. */
@Composable private fun BrowserQuestion(question: BrowserFrame.Question, mine: Boolean, send: (BrowserInput) -> Unit) {
    var answer by remember { mutableStateOf("") }
    val reply = { accept: Boolean -> send(BrowserInput.Dialog(accept, answer.takeIf { question.kind == "prompt" })) }
    // A page is often as white as the card.
    Column(Modifier.padding(Space.s24).shadow(12.dp, RoundedRectangle(Radius.l)).background(Palette.background).keepsTaps().padding(Space.s16),
        Arrangement.spacedBy(Space.s12)) {
        Text(tr("The page asks"), style = Type.footnote, color = Palette.secondary)
        Text(question.text, style = Type.body, color = Palette.text)
        if (question.kind == "prompt") FieldBox(answer, { answer = it }, "Answer")
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(Space.s8, Alignment.End)) {
            if (question.kind != "alert") SecondaryButton("Cancel", enabled = mine) { reply(false) }
            PrimaryButton("OK", enabled = mine) { reply(true) }
        }
    }
}
