package com.codync.android

import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.content.ReceiveContentListener
import androidx.compose.foundation.content.TransferableContent
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import kotlinx.coroutines.launch

/**
 * The message box under a chat, as iOS `Composer`: a glass + for files, a glass field whose
 * trailing button morphs between call, send, stop and interrupt. `onInterrupt` cuts the bot off
 * while it speaks in a voice call. `replyTo` is the message the next send quotes, shown on top. `about`: the box over an
 * artifact's page, which `replyTo` is then the card of; `draftKey` is then the artifact's draft, apart from the chat's.
 * `queued`: the user's messages waiting behind the bot's work, shown on top ([QueuedMessages]). `dictationService`: what
 * dictation asks of the computer and the phone, and `calls` what keeps a press meant for Stop from calling, a test's own in a test.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable internal fun MessageComposer(bot: Bot, state: AppState, store: AppStore, onCall: (() -> Unit)?,
    onInterrupt: (() -> Unit)? = null, replyTo: ReplyQuote? = null, cancelReply: () -> Unit = {}, about: ArtifactBox? = null,
    draftKey: String = bot.id, queued: List<Entry> = emptyList(), restoreReply: (ReplyQuote) -> Unit = {},
    dictationService: (Context) -> DictationService = store::dictationService, calls: CallGuard = remember { CallGuard() },
    modifier: Modifier = Modifier) {
    val draft = state.drafts[draftKey]
    val text = rememberTextFieldState(initialText = draft?.text.orEmpty())
    // The commands a `/<name>` word in the box stands for, drawn as capsules in the text, which stays the draft as typed.
    val capsuleCommands = SlashCommands.all(bot, state)
    /** The draft: what the box holds. */
    fun current(): String = text.text.toString()
    /** Puts [value] in the box. */
    fun show(value: String) = text.setTextAndPlaceCursorAtEnd(value)
    val files = draft?.files.orEmpty()
    val queuing = "draft-send:$draftKey" in state.busy
    val importing = "attachments" in state.busy
    // What this box sent to the store, so a draft set elsewhere (a routine request) can be told from our own echo.
    val echoes = remember(draftKey) { ArrayDeque<String>() }
    CommandEdits(text, draftKey, capsuleCommands) { value ->
        echoes.addLast(value); while (echoes.size > 32) echoes.removeFirst()
        store.editDraft(draftKey, value)
    }
    // Choosing a message to reply to goes straight to typing; one chosen before the app was made anew does where its tab shows.
    val focus = remember { FocusRequester() }
    val onScreen = LocalTabShown.current
    LaunchedEffect(replyTo?.id) { if (replyTo != null && about == null && onScreen) focus.requestFocus() }
    LaunchedEffect(about?.opened) { if (about?.opened == ArtifactBoxToggle.Button) focus.requestFocus() }
    LaunchedEffect(draft?.text) {
        val external = draft?.text.orEmpty()
        if (external != current() && external !in echoes) show(external)
    }
    // A queued message brought back here: its words show (even ones this box typed once), its quote returns, the box flashes.
    val flash = recallFlash(state.lastRecall, draftKey) { recall ->
        show(state.drafts[draftKey]?.text.orEmpty())
        recall.reply?.takeIf { about == null }?.let(restoreReply)
        focus.requestFocus()
    }
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    // Dictation stops with its chat or draft (another chat, an artifact's box) and when the box goes or its tab hides.
    val dictation = remember(draftKey) { Dictation(context, scope) }
    OnLeave(dictation) { it.stop() }
    val receiver = fileReceiver(store, draftKey, importing || queuing)
    val online = state.actualConnection is LinkState.Ready
    val empty = current().isBlank() && files.isEmpty()
    // Offline computers still take text (`holdsText`). Files need the computer. The words still being said or transcribed go
    // too, whatever the box holds already.
    val canSend = (!empty || dictation.busy) && !importing && !queuing && (online || state.holdsText && files.isEmpty())
    val working = bot.isWorking(bot.id)
    val bare = current().isEmpty() && files.isEmpty()
    val trailing = when {
        // Beside the dictation bar it sends, and never stops the bot.
        dictation.busy -> ComposerButton.Send
        onInterrupt != null && bare -> ComposerButton.Interrupt
        working && bare -> ComposerButton.Stop
        onCall != null && bare -> ComposerButton.Call
        else -> ComposerButton.Send
    }
    val placeholder = when {
        about != null -> messageAbout(about.title)
        replyTo != null -> tr("Reply…")
        bot.kind == "group" -> tr("Message · @ to pick")
        working -> tr("Queue a message for {name}").replace("{name}", bot.name)
        else -> tr("Ask {name}").replace("{name}", bot.name)
    }
    val typed = current()
    val members = bot.memberBots(state.bots)
    // The `/partial` at the caret: the whole draft lists every command, mid-text only the skills.
    val slash = text.slashTrigger()
    // A plan thread opens from a bot's own chat, on a host that has them.
    val planThreads = state.planThreads && bot.kind != "group"
    // A group on another computer runs that one's commands, which it takes from nobody else.
    val commands = slash?.takeIf { bot.ownedBy == null }?.let { SlashCommands.list(bot, it.query, state.plugins?.skills.orEmpty(), members, it.place, planThreads) }.orEmpty()
    RefreshSkillsOnSlash(slash, state, store)
    // The one way a group's box differs: @ asks one of its bots.
    val mentions = if (bot.kind != "group") emptyList() else mentionQuery(typed, members)?.let { query ->
        members.filter { query.isEmpty() || it.name.contains(query, true) }
    }.orEmpty()
    fun clear() = show("")
    // Why a Plan item just chosen opens no plan thread here (the bot's `planUnavailable`), shown as a notice.
    var planHeldBack by remember { mutableStateOf<String?>(null) }
    /** Where the bot's chat opens no plan thread: says why instead, counts it, and returns true (iOS `holdsBackPlan`). */
    fun holdsBackPlan(at: PlanUnavailableAt): Boolean {
        val unavailable = bot.planUnavailable ?: return false
        Analytics.capture(AnalyticsEvent.PlanUnavailable(unavailable.reason, at))
        planHeldBack = unavailable.text
        return true
    }
    // The + menu's Plan: `/plan ` before what is in the box, to write the topic after (not in an artifact's box); where the
    // chat opens none, why.
    val fillPlan: (() -> Unit)? = if (planThreads && about == null) {
        { if (!holdsBackPlan(PlanUnavailableAt.Menu)) { current().let { show(if (it.startsWith("/plan ")) it else "/plan $it") }; focus.requestFocus() } }
    } else null
    fun mention(member: Bot) = show(typed.substring(0, typed.lastIndexOf('@')) + "@${members.mention(member)} ")
    fun run(command: SlashCommand) {
        when {
            command.newSession -> { store.newSession(bot, NewSessionVia.Command); clear() }
            command == SlashCommands.HELD_BACK_PLAN && holdsBackPlan(PlanUnavailableAt.Command) -> Unit
            else -> text.fillCommand(command.name)
        }
    }
    fun sendNow() {
        // A start still waiting (the key check) never opens the microphone after the send.
        dictation.stop()
        // The box now, not as composed: a send after dictation has the transcript too.
        val message = current()
        val command = if (files.isEmpty()) SlashCommands.builtIn(bot, message, planThreads) else null
        if (command != null) run(command) else store.sendDraft(draftKey, bot.id, message, replyTo) {
            clear()
            cancelReply()
            // The page has the screen again while the bot works on it.
            about?.fold(ArtifactBoxToggle.Sent)
        }
    }
    // The composition current when the transcript arrives: a reply cancelled while it transcribes stays cancelled.
    val latestSend by rememberUpdatedState(::sendNow)
    // Sent once the words still on their way are in the box, with what was typed.
    fun send() = if (dictation.busy) dictation.finishToSend { latestSend() } else sendNow()
    // Folds the box over an artifact's page away, once the words still on their way are in it.
    fun fold(by: ArtifactBoxToggle) = dictation.finishToFold {
        // The store hears of an edit a frame late, and the box may be gone by then.
        store.editDraft(draftKey, current())
        about?.fold(by)
    }
    BackHandler(about?.opened != null) { fold(ArtifactBoxToggle.Back) }
    DictationNotices(dictation, state, store)
    NoticeDialog("Plan", planHeldBack != null, { planHeldBack = null }, planHeldBack)
    // The camera card (+ → Camera) in the box's place; another chat's box never opens on it.
    var camera by remember(draftKey) { mutableStateOf(false) }
    val focusManager = LocalFocusManager.current
    var focused by remember { mutableStateOf(false) }
    val opening = remember(draftKey) { BoxOpening() }
    FollowsWriting(opening, focused, focus)
    val shape = ComposerShape.of(opening.isOpen || about != null, empty = typed.isEmpty(), dictating = dictation.busy)
    HoldsBox(dictation.needsKey, opening)
    val running = if (bot.kind == "group") null else BoxModel(modelChipName(state, store, bot.chatPick.login, bot.chatPick.model) ?: tr("Default"),
        recovered = bot.agentStep.takeIf { about == null }?.headBack)
    CompositionLocalProvider(LocalBoxOpening provides opening) {
    BoxUnderLists(modifier) {
    QueuedMessages(queued, state, store, Modifier.padding(horizontal = Space.s16), edit = { store.recallQueued(it, draftKey) })
    CommandListSlot(commands, state, ::run)
    AnimatedVisibility(mentions.isNotEmpty(), enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
        exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
        MentionList(mentions, state.bots, ::mention, Modifier.padding(horizontal = Space.s16))
    }
    BoxOrCamera(camera, store, draftKey, { camera = false }) {
    BoxGlass(shape, flash, about) {
        // Each quote keeps its own bar through the transition, so a cancelled one fades out with its text.
        AnimatedContent(replyTo?.text?.takeIf { about == null }, transitionSpec = { fadeIn(Motion.fade()) togetherWith fadeOut(Motion.fade()) },
            label = "Reply") { quote ->
            if (quote != null) Row(Modifier.padding(start = Space.s16, end = Space.s6, top = Space.s8), verticalAlignment = Alignment.CenterVertically) {
                QuoteLine(quote, Modifier.weight(1f))
                IconButton("Cancel reply", "xmark", action = cancelReply)
            }
        }
        DraftFiles(files, store, draftKey)
        ComposerInput(text, placeholder, trailing, canSend, shape, opening, { focused = it }, enabled = !queuing, running = running, calls = calls.takeIf { about == null },
            marks = { SlashCommands.marks(it, capsuleCommands, later = true) }, agentRegistry = { agentRegistry(state, it) }, field = Modifier.contentReceiver(receiver), focus = focus,
            fold = about?.let { { fold(ArtifactBoxToggle.Button) } },
            // At rest the words have the + before them, and the microphone and the call button after.
            beside = PaddingValues(start = ComposerRow.button, end = ComposerRow.button + Space.s8 + ComposerRow.call),
            dictating = dictation.busy, bar = { DictationBar(dictation, ComposerRow.button) },
            leading = { AddFilesButton(store, draftKey, enabled = !queuing, camera = { dictation.stop(); focusManager.clearFocus(); camera = true },
                plan = fillPlan, planHeldBack = bot.planUnavailable != null) }, accessory = { written ->
            // A bot's own chat: a group's bots each run on their own.
            if (bot.kind != "group") Box(Modifier.weight(1f, fill = false).waits(written)) { ModelChip(bot, state, store) }
            DictationButton(dictation, store, dictationService, ComposerRow.button, Modifier.waits(written), { current() }) { change -> show(change(current())) }
        }) {
            when (trailing) {
                ComposerButton.Interrupt -> onInterrupt?.invoke()
                ComposerButton.Stop -> store.command("stop", body("botId" to bot.id))
                // The call takes the microphone.
                ComposerButton.Call -> if (calls.startsCall()) { dictation.stop(); onCall?.invoke() }
                ComposerButton.Send -> send()
            }
        }
    }
    }
    }
    }
}

/**
 * The chat's box under a task's thread, with its + for files where the computer takes them ([takesFiles]) but no
 * microphone: [send] takes what was typed (the draft's files go with it), only while the computer is there to take it.
 * What is typed and added is saved under [draftKey], as a chat's draft is. The messages waiting behind the thread's turn
 * show on top as a chat's do ([queued], with [steer] and [remove]). [accessory]: what the thread runs on, in the box's row;
 * while the thread is [working], an empty box's button is Stop ([stop]). Send waits while the box isn't [ready]; [send]
 * empties the box when it calls its second argument. [bot]: the thread's bot, whose skills and agent commands a `/` lists and
 * the box draws as capsules, as the chat's box does (not `/side`, `/new` or `/plan`, the bot's own chat's); a new thread's box has none.
 * [typing]: the box is to take the keyboard, once; [typed] hears that it did. [opening]: a new thread's page has its choices
 * over the box as that says. [running]: what it runs on, said at rest.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable internal fun ThreadComposer(state: AppState, store: AppStore, draftKey: String, takesFiles: Boolean, queued: List<Entry> = emptyList(),
    steer: (Entry) -> Unit = {}, remove: (Entry) -> Unit = {}, edit: ((Entry) -> Unit)? = null, working: Boolean = false, stop: () -> Unit = {},
    accessory: @Composable RowScope.(written: () -> Float) -> Unit = {}, placeholder: String = tr("Message this thread"), ready: Boolean = true, bot: Bot? = null,
    modifier: Modifier = Modifier, typing: Boolean = false, typed: () -> Unit = {}, opening: BoxOpening = remember(draftKey) { BoxOpening() }, running: BoxModel? = null,
    send: (String, clear: () -> Unit) -> Unit) {
    val text = rememberTextFieldState(initialText = state.drafts[draftKey]?.text.orEmpty())
    val focus = remember { FocusRequester() }
    LaunchedEffect(typing) {
        if (!typing) return@LaunchedEffect
        focus.requestFocus()
        typed()
    }
    val capsuleCommands = bot?.let { SlashCommands.all(it, state, inThread = true) }.orEmpty()
    // What the box last wrote in its draft. Once that says something else, the box does too (iOS: it holds the draft itself): a new thread's
    // words went with the thread they started, maybe from a page before this one, or they are for another computer now.
    var written by remember(draftKey) { mutableStateOf(text.text.toString()) }
    CommandEdits(text, draftKey, capsuleCommands) { written = it; store.editDraft(draftKey, it) }
    LaunchedEffect(store, draftKey, state.drafts[draftKey]?.text) {
        // As the store has it by now: what the page was drawn from may be a letter behind.
        val draft = store.state.value.drafts[draftKey]?.text.orEmpty()
        if (draft != written) text.setTextAndPlaceCursorAtEnd(draft)
    }
    val slash = if (bot != null) text.slashTrigger() else null
    val commands = if (bot != null && slash != null) {
        SlashCommands.list(bot, slash.query, state.plugins?.skills.orEmpty(), place = slash.place, inThread = true)
    } else emptyList()
    RefreshSkillsOnSlash(slash, state, store)
    val files = state.drafts[draftKey]?.files.orEmpty()
    val importing = "attachments" in state.busy
    val canSend = (text.text.isNotBlank() || files.isNotEmpty()) && !importing && ready && state.actualConnection is LinkState.Ready
    CompositionLocalProvider(LocalBoxOpening provides opening) {
    BoxUnderLists(modifier) {
        QueuedMessages(queued, state, store, Modifier.padding(horizontal = Space.s16), steer, remove, edit)
        CommandListSlot(commands, state) { text.fillCommand(it.name) }
        val flash = recallFlash(state.lastRecall, draftKey) { text.setTextAndPlaceCursorAtEnd(state.drafts[draftKey]?.text.orEmpty()) }
        var camera by remember(draftKey) { mutableStateOf(false) }
        val focusManager = LocalFocusManager.current
        var focused by remember { mutableStateOf(false) }
        FollowsWriting(opening, focused, focus)
        val shape = ComposerShape.of(opening.isOpen)
        BoxOrCamera(camera, store, draftKey, { camera = false }) {
        BoxGlass(shape, flash) {
            DraftFiles(files, store, draftKey)
            val trailing = if (working && text.text.isEmpty() && files.isEmpty()) ComposerButton.Stop else ComposerButton.Send
            ComposerInput(text, placeholder, trailing, canSend, shape, opening, { focused = it }, marks = { SlashCommands.marks(it, capsuleCommands, later = true) }, agentRegistry = { agentRegistry(state, it) },
                overMessages = draftKey != NEW_THREAD_DRAFT, focus = focus, running = running,
                field = Modifier.semantics { contentDescription = placeholder }.contentReceiver(fileReceiver(store, draftKey, importing || !takesFiles)),
                beside = PaddingValues(start = if (takesFiles) ComposerRow.button else 0.dp, end = ComposerRow.button),
                leading = { if (takesFiles) AddFilesButton(store, draftKey, enabled = true, camera = { focusManager.clearFocus(); camera = true }) },
                accessory = accessory) {
                if (trailing == ComposerButton.Stop) stop()
                else send(text.text.toString()) { text.clearText() }
            }
        }
        }
    }
    }
}

/**
 * A message box's glass around what it quotes, its files, its words and its row. It grows and shrinks at its top: the row at
 * its end stays under a finger. [flash]: a queued message came back here; [about]: over an artifact's page.
 */
@Composable private fun BoxGlass(shape: ComposerShape, flash: Animatable<Float, *>, about: ArtifactBox? = null, content: @Composable ColumnScope.() -> Unit) {
    // One row ends in half circles, around its round buttons.
    val corner by animateDpAsState(if (shape == ComposerShape.Over) Radius.xl else ComposerRow.height / 2, Motion.layout(), label = "Corner")
    Column(Modifier.fillMaxWidth().padding(start = Space.s16, end = Space.s16, top = Space.s6, bottom = Space.s16).boxGlass(about, corner)
        .recallOutline(flash, corner).animateContentSize(Motion.layoutSize, Alignment.BottomStart), content = content)
}

/** What is dropped or pasted into a box's field: content files go to draft [draftKey]; nothing is taken while [busy]. */
@OptIn(ExperimentalFoundationApi::class)
@Composable private fun fileReceiver(store: AppStore, draftKey: String, busy: Boolean) = remember(draftKey, busy) { ReceiveContentListener { content ->
    if (busy) content else {
        val uris = mutableListOf<android.net.Uri>()
        val remaining = content.consume { item -> item.uri?.takeIf { it.scheme == "content" }?.let { uris.add(it); true } ?: false }
        // Drops and keyboard inserts attach too; only the field's own Paste counts as one.
        if (uris.isNotEmpty()) store.importDraftFiles(draftKey, uris, PasteFrom.Field.takeIf { content.source == TransferableContent.Source.Clipboard })
        remaining
    }
} }

/**
 * The message box, or in its place the camera card ([camera], + → Camera), which grows out of the box's + and shrinks back
 * into it, also with Back and as its tab hides; its photo goes to draft [draftKey].
 */
@Composable private fun BoxOrCamera(camera: Boolean, store: AppStore, draftKey: String, close: () -> Unit, box: @Composable () -> Unit) {
    BackHandler(camera, close)
    OnLeave(Unit) { close() }
    val corner = TransformOrigin(0f, 1f)
    AnimatedContent(camera, transitionSpec = {
        if (targetState) (fadeIn(Motion.fade()) + scaleIn(Motion.layout(), 0.6f, corner)) togetherWith fadeOut(Motion.fade())
        else fadeIn(Motion.fade()) togetherWith (fadeOut(Motion.fade()) + scaleOut(Motion.layout(), 0.6f, corner))
    }, label = "Camera") { shown ->
        if (shown) CameraCard({ store.attachCameraPhoto(draftKey, it) }, close,
            Modifier.padding(start = Space.s16, end = Space.s16, top = Space.s6, bottom = Space.s16))
        else box()
    }
}

/** A box's +, a light circle as the mic's capsule: the camera ([camera]), photos, files, or the files the clipboard holds, added to draft [draftKey];
 *  then, in a bot's chat on a host with plan threads, Plan ([plan], which fills in `/plan `). */
@Composable private fun AddFilesButton(store: AppStore, draftKey: String, enabled: Boolean, camera: () -> Unit, plan: (() -> Unit)? = null,
    planHeldBack: Boolean = false) {
    val clipboard = LocalClipboard.current
    val clips = LocalContext.current.getSystemService(ClipboardManager::class.java)
    val scope = rememberCoroutineScope()
    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(10)) { uris ->
        store.importDraftFiles(draftKey, uris)
    }
    val documents = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        store.importDraftFiles(draftKey, uris)
    }
    DropdownMenu({ buildList {
        add(MenuItem("Camera", icon = "camera", action = camera))
        add(MenuItem("Photos", icon = "photo.on.rectangle") { photos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) })
        add(MenuItem("Files", icon = "folder") { documents.launch(arrayOf("*/*")) })
        // Only the clip's description: reading the clip itself would show Android's paste notice.
        if (clipOffersFiles(clips.primaryClipDescription?.mimeTypes().orEmpty())) add(MenuItem("Paste", icon = "doc.on.clipboard") { scope.launch {
            val data = clipboard.getClipEntry()?.clipData
            val uris = if (data == null) emptyList() else (0 until data.itemCount).mapNotNull { data.getItemAt(it).uri?.takeIf { uri -> uri.scheme == "content" } }
            store.importDraftFiles(draftKey, uris, PasteFrom.Menu)
        } })
        // Where the chat opens no plan thread it says so under its title, and why when chosen.
        plan?.let { add(MenuItem("Plan", icon = "list.bullet.clipboard", detail = PlanUnavailable.ITEM_DETAIL.takeIf { planHeldBack }, action = it)) }
    } }, Modifier.size(ComposerRow.button).clip(Capsule()).background(Palette.bubbleAgent), enabled = enabled, label = "Add files") {
        Symbol("plus", size = 20.dp, tint = Palette.text)
    }
}

/** The files of draft [draftKey] above its field, each with its remove button. */
@Composable private fun DraftFiles(files: List<OutgoingFile>, store: AppStore, draftKey: String) {
    if (files.isNotEmpty()) Row(Modifier.scrollsAcross().padding(start = Space.s10, end = Space.s10, top = Space.s8),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        for (file in files) ComposerAttachment(file) { store.removeDraftFile(draftKey, file) }
    }
}

/** The `/` being typed at the caret, while nothing is selected. */
private fun TextFieldState.slashTrigger(): SlashTrigger? =
    selection.takeIf { it.collapsed }?.let { SlashTrigger.at(text.toString(), it.start) }

/** `/<name> ` in place of [trigger]'s `/partial`, the caret after it. */
private fun TextFieldState.fill(trigger: SlashTrigger, name: String) {
    val (filled, caret) = trigger.fill(name, text.toString())
    edit { replace(0, length, filled); placeCursorBeforeCharAt(caret) }
}

/** `/<name> ` in place of the `/partial` at the caret (the whole box, when the caret moved off it). */
private fun TextFieldState.fillCommand(name: String) = slashTrigger()?.let { fill(it, name) } ?: setTextAndPlaceCursorAtEnd("/$name ")

/**
 * A box's edits as its `/<name>` capsules take them ([commands]: what a capsule may stand for, as `capsuleWords` reads
 * them): Backspace at a capsule's end takes the whole command, as the desktop's capsule goes; every other edit goes to [edit]
 * (the draft under [draftKey]).
 */
@Composable private fun CommandEdits(text: TextFieldState, draftKey: String, commands: List<SlashCommand>, edit: (String) -> Unit) {
    val commandsNow by rememberUpdatedState(commands)
    val editNow by rememberUpdatedState(edit)
    LaunchedEffect(text, draftKey) {
        var before = text.text.toString()
        // The text and its caret from the same snapshot: the caret tells which run a change took out.
        snapshotFlow { text.text.toString() to text.selection }.collect { (value, selection) ->
            val old = before.also { before = value }
            val editCaret = selection.start.takeIf { selection.collapsed }
            SlashCommands.wholeCommandDeleted(old, value, editCaret, commandsNow, later = true)?.let { (rest, caret) ->
                text.edit { replace(0, length, rest); placeCursorBeforeCharAt(caret) }
                Analytics.capture(AnalyticsEvent.SkillChipRemoved(leading = caret == 0, several = old.length - value.length > 1))
                return@collect
            }
            editNow(value)
        }
    }
}

/** Lists the computer's skills again, once each time a `/` opens a box's command list ([slash]: the `/partial` at its caret). */
@Composable private fun RefreshSkillsOnSlash(slash: SlashTrigger?, state: AppState, store: AppStore) {
    val starting = slash?.query?.isEmpty() == true
    LaunchedEffect(starting) { if (starting && state.actualConnection is LinkState.Ready) store.refreshPlugins() }
}

/** A box's `/` list above it, [commands] matching what is typed; [pick] takes the one tapped. */
@Composable private fun CommandListSlot(commands: List<SlashCommand>, state: AppState, pick: (SlashCommand) -> Unit) =
    AnimatedVisibility(commands.isNotEmpty(), enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
        exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
        CommandList(commands, backendNamer(state), { agentRegistry(state, it) }, pick, Modifier.padding(horizontal = Space.s16))
    }

/**
 * A composer's text and its row, as [shape] has them ([ComposerRows]): [leading] (the +), [accessory] (what the bot runs on,
 * the microphone; how far the box is written in, for what waits for that) and the one [trailing] button, which runs [act].
 * [beside]: what the buttons take of the one row. At rest the words are one line, cut at its end, and [running] says what they go to.
 * [field]: what the text takes besides typing (pasted files), and [focuses] hears when it has the keyboard, which [focus] asks for.
 * [marks]: the command words of a text to draw as capsules ([CommandCapsules]), their logos by [agentRegistry].
 * [fold]: over an artifact's page, folds the box away, by a button beside the text. [overMessages]: they are read and dragged
 * while one is typed, so the keyboard stays up for that. [calls]: a chat's box, whose button is the call button at times,
 * behind this guard.
 */
@Composable private fun ComposerInput(text: TextFieldState, placeholder: String, trailing: ComposerButton, canSend: Boolean, shape: ComposerShape, opening: BoxOpening,
    focuses: (Boolean) -> Unit, beside: PaddingValues, enabled: Boolean = true, calls: CallGuard? = null,
    marks: (String) -> List<CommandMark> = { emptyList() }, agentRegistry: (String) -> String = { it }, field: Modifier = Modifier,
    focus: FocusRequester, fold: (() -> Unit)? = null, overMessages: Boolean = fold == null, running: BoxModel? = null,
    dictating: Boolean = false, bar: @Composable () -> Unit = {},
    leading: @Composable () -> Unit = {}, accessory: @Composable RowScope.(written: () -> Float) -> Unit = {}, act: () -> Unit) {
    val written = animateFloatAsState(if (shape == ComposerShape.Over) 1f else 0f, Motion.layout(), label = "Written in")
    val rests = !opening.isOpen && fold == null && !dictating
    val recovered = running?.recovered?.takeIf { rests }
    val runsOn = running?.let { "${tr("Model")}: ${it.name}" }?.takeIf { rests }
    val sides = if (recovered == null) beside else PaddingValues(start = beside.calculateStartPadding(LayoutDirection.Ltr),
        end = beside.calculateEndPadding(LayoutDirection.Ltr) + Space.s8 + ComposerRow.button)
    ComposerRows(shape, { written.value }, sides, write = { focus.requestFocus() }, Modifier.tellsWhenCut { Analytics.capture(AnalyticsEvent.MessageBoxCut) }, words = {
        // A hardware keyboard's Enter is a new line; Ctrl/Meta+Enter (⌘↩ on iOS) sends, and never stops or calls.
        val sendKey = Modifier.onPreviewKeyEvent { e ->
            val ctrlEnter = e.type == KeyEventType.KeyDown && e.key == Key.Enter && (e.isCtrlPressed || e.isMetaPressed)
            if (ctrlEnter && trailing == ComposerButton.Send && canSend) act()
            ctrlEnter
        }
        val capsuleLayer = remember(text) { CommandCapsules(text) }
        Row {
            BasicTextField(state = text, enabled = enabled, modifier = Modifier.weight(1f).padding(horizontal = Space.s10, vertical = ComposerRow.over)
                .canDoWith(Type.body.line()).focusRequester(focus).onFocusChanged { focuses(it.isFocused) }.then(field).then(sendKey).keepsSwipesWhileTyping()
                // TalkBack's way to the model at rest, where its button doesn't show.
                .semantics { if (runsOn != null) customActions = listOf(CustomAccessibilityAction(runsOn) { opening.askModel(MessageBoxModel.Action); true }) }
                .then(if (overMessages) Modifier.keepsKeyboard() else Modifier.keepsKeyboardWhileScrolled { capsuleLayer.scroll.maxValue > 0 }),
                textStyle = Type.body.copy(color = Palette.text).readsItsOwnWay, cursorBrush = SolidColor(Palette.accent),
                lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = if (rests) 1 else 8), onTextLayout = { capsuleLayer.layout = it }, scrollState = capsuleLayer.scroll,
                outputTransformation = capsuleLayer.look(marks),
                // The text takes the box's whole width, so one read from the right starts at its right edge.
                decorator = { input -> Box(propagateMinConstraints = true) {
                    // Over an artifact's page the quietest ink doesn't read. At rest it stands in the middle.
                    if (text.text.isEmpty()) Text(placeholder, style = Type.body, color = if (fold == null) Palette.tertiary else Palette.secondary,
                        textAlign = if (rests) TextAlign.Center else TextAlign.Start, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    // A field can't cut its words at a line's end.
                    else if (rests) Text(text.text.lines().joinToString(" "), Modifier.clearAndSetSemantics { }, style = Type.body.copy(color = Palette.text).readsItsOwnWay,
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Box(Modifier.alpha(if (rests) 0f else 1f).then(capsuleLayer.drawn(marks, Palette.field)), propagateMinConstraints = true) {
                        input()
                        with(capsuleLayer) { Icons(marks, agentRegistry) }
                    }
                } })
            fold?.let { IconButton("Collapse", "chevron.down", action = it) }
        }
    }) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Crossfade(dictating, Modifier.weight(1f), Motion.morph(), label = "Dictation") { shown ->
                if (shown) bar()
                else Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                    leading()
                    Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Space.s8, Alignment.End)) {
                        recovered?.let { RestingFallback(it) { opening.askModel(MessageBoxModel.Fallback) } }
                        accessory { written.value }
                    }
                }
            }
            // Whichever shows, the call button's room is kept, so what lies beside it never moves under a finger.
            TrailingButton(trailing, canSend, calls, if (calls != null && !dictating) Modifier.width(ComposerRow.call).wrapContentWidth(Alignment.End) else Modifier, act)
        }
    }
}

/** One button that morphs between call, send, stop and interrupt: its symbol swaps, its fill crossfades and the capsule narrows. */
@Composable private fun TrailingButton(state: ComposerButton, canSend: Boolean, calls: CallGuard?, modifier: Modifier, action: () -> Unit) {
    val enabled = state != ComposerButton.Send || canSend
    val fill by animateColorAsState(when {
        state == ComposerButton.Interrupt -> Palette.dangerFill
        state == ComposerButton.Send && !canSend -> Palette.accentDim
        else -> Palette.accentFill
    }, Motion.morph(), label = "Fill")
    val ink by animateColorAsState(when {
        state == ComposerButton.Interrupt -> Palette.onDanger
        state == ComposerButton.Send && !canSend -> Palette.tertiary
        else -> Palette.onAccent
    }, Motion.morph(), label = "Ink")
    val width by animateDpAsState(if (state == ComposerButton.Call) ComposerRow.call else ComposerRow.button, Motion.morph(), label = "Width")
    val (source, pressed) = rememberPress()
    calls?.Watch(state, source)
    val label = tr(when (state) { ComposerButton.Interrupt -> "Interrupt"; ComposerButton.Stop -> "Stop"; ComposerButton.Call -> "Call"; ComposerButton.Send -> "Send" })
    Box(modifier.pressScale(pressed).size(width, ComposerRow.button).clip(Capsule()).background(fill)
        .clickable(source, null, enabled = enabled, role = Role.Button, onClick = action)
        .semantics { contentDescription = label },
        contentAlignment = Alignment.Center) {
        AnimatedContent(state, transitionSpec = { (fadeIn(Motion.morph()) + scaleIn(Motion.morph(), 0.6f)) togetherWith
            (fadeOut(Motion.morph()) + scaleOut(Motion.morph(), 0.6f)) }, label = "Symbol") { shown ->
            when (shown) {
                ComposerButton.Interrupt, ComposerButton.Stop -> Symbol("stop.fill", size = 16.dp, tint = ink)
                ComposerButton.Call -> Symbol("waveform", size = 20.dp, tint = ink)
                ComposerButton.Send -> Symbol("arrow.up", size = 19.dp, tint = ink)
            }
        }
    }
}

/**
 * Whether the clipboard holds what Paste can attach (iOS: images or URLs), from its MIME types alone.
 * Text, HTML and intents carry no file; any other type comes from a URI item.
 */
internal fun clipOffersFiles(mimeTypes: List<String>): Boolean =
    mimeTypes.any { it !in listOf(ClipDescription.MIMETYPE_TEXT_PLAIN, ClipDescription.MIMETYPE_TEXT_HTML, ClipDescription.MIMETYPE_TEXT_INTENT) }

private fun ClipDescription.mimeTypes(): List<String> = (0 until mimeTypeCount).map(::getMimeType)

