package com.codync.android

import android.content.ClipData
import android.content.ClipDescription
import android.os.Build
import android.os.PersistableBundle
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.LinkState
import com.codync.android.core.Routine
import com.codync.android.core.RoutineDraft
import com.codync.android.core.RoutineScheduleDraft
import com.codync.android.core.RoutineSchedulePreview
import com.codync.android.core.RoutineWebhook
import com.codync.android.core.TimeZones
import com.codync.android.core.TimeoutUnit
import com.codync.android.core.canEdit
import com.codync.android.core.folderName
import com.codync.android.core.routineRepeats
import com.codync.android.core.routineTimeoutChoices
import com.codync.android.design.*
import android.icu.text.MeasureFormat
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import java.text.DateFormat
import java.text.DateFormatSymbols
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * What the bot set itself to do later, on its details' Details page above its routines ([RoutinesView] keeps the
 * listing current); nothing with none. A follow-up is the bot's own one-off, not a standing routine: a dashed
 * outline, a clock and a way to drop it.
 */
@Composable internal fun FollowUpsSection(bot: Bot, state: AppState, store: AppStore) {
    val followUps = state.routines[bot.id]?.followUps.orEmpty()
    if (followUps.isEmpty()) return
    val idle = state.actualConnection is LinkState.Ready && "routines:${bot.id}" !in state.busy
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        SectionHeading("Later", Modifier.padding(start = 2.dp))
        for (followUp in followUps) {
            Row(Modifier.outlinedCard(vertical = 0.dp, dashed = true), verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Symbol("clock", Modifier.padding(top = 12.dp), size = 13.dp, tint = Palette.secondary)
                Column(Modifier.weight(1f).padding(vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(followUp.note, style = Type.system(13f), color = Palette.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(tr(followUp.line(appLocale())), style = Type.caption, color = Palette.secondary)
                }
                IconButton("Cancel follow-up", "xmark", Modifier.padding(top = 2.dp).offset(x = 6.dp), enabled = idle) {
                    store.cancelFollowUp(bot.id, followUp.id)
                }
            }
        }
    }
}

/**
 * A bot's routines, on its details' Details page (iOS `RoutinesView`); a row opens its editor.
 * `initialId`: open on that routine's editor (a run's notice in the chat was tapped).
 */
@Composable fun RoutinesView(bot: Bot, state: AppState, store: AppStore, initialId: String?) {
    val online = state.actualConnection is LinkState.Ready
    val listing = state.routines[bot.id]
    val busy = "routines:${bot.id}" in state.busy
    // The open editor: on a routine (its id), or "" setting up a new one.
    var editing by remember(bot.id) { mutableStateOf(initialId) }
    LaunchedEffect(bot.id, online) { if (online) while (true) { store.loadRoutines(bot.id); delay(3_000) } }
    // One group, like the page's other sections: a row per routine, or the one line that says how to get one.
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        val routines = listing?.routines.orEmpty()
        val add: @Composable RowScope.() -> Unit = { IconButton("Set up a routine", "plus", enabled = online) { editing = "" } }
        CardSection("Routines", footer = if (routines.isNotEmpty()) null
            else if (listing != null) "No routines yet. Ask the bot for one, or set it up yourself with +." else "Loading routines…", accessory = add) {
            for (routine in routines) row {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Column(Modifier.weight(1f).plainButton { editing = routine.id }, verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(routine.name, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(listing?.summary(routine, translator()).orEmpty(), style = Type.caption,
                            color = if (routine.lastError == null) Palette.tertiary else Palette.danger, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    CodyncSwitch(routine.enabled, { store.routineAction(bot.id, routine.id, "setRoutineEnabled", it) },
                        Modifier.width(34.dp).semantics { contentDescription = routine.name }, enabled = online && !busy) {}
                }
            }
        }
    }
    // Item-based, so the editor always gets the routine it was opened on; it opens once that routine is listed.
    CodyncSheet(editing?.takeIf { listing.canEdit(it) }, { editing = null }) { id ->
        // The list is part of the bot's details; a routine's editor is the routines screen, as on the iPhone.
        AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Routines))
        RoutineEditor(bot.id, listing?.routines?.firstOrNull { it.id == id }, state, store) { saved ->
            // A new webhook routine stays open: its URL and key exist only now.
            editing = if (id.isEmpty() && saved?.hasWebhook == true) saved.id else null
        }
    }
}

/** Set up or edit one routine (iOS `RoutineEditorView`); `saved` gets the routine, or null once it's deleted. */
@Composable private fun RoutineEditor(botId: String, routine: Routine?, state: AppState, store: AppStore, saved: (Routine?) -> Unit) {
    var draft by remember(routine?.id) {
        mutableStateOf(RoutineDraft(routine?.id, routine?.name.orEmpty(), routine?.instruction.orEmpty(), timeoutSeconds = (routine?.timeoutSeconds ?: 3600).toString(),
            folder = routine?.folder))
    }
    var loaded by remember(routine?.id) { mutableStateOf(false) }
    var loadAttempt by remember { mutableIntStateOf(0) }
    var checkAttempt by remember { mutableIntStateOf(0) }
    var preview by remember { mutableStateOf<RoutineSchedulePreview?>(null) }
    var checked by remember { mutableStateOf<RoutineScheduleDraft?>(null) }
    var previewError by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var confirmDelete by remember { mutableStateOf(false) }
    var choosingZone by remember { mutableStateOf(false) }
    var choosingFolder by remember { mutableStateOf(false) }
    var started by remember { mutableStateOf(false) }
    val busy = "routines:$botId" in state.busy
    val online = state.actualConnection is LinkState.Ready
    LaunchedEffect(routine?.id, loadAttempt) {
        try {
            val result = store.routineSchedule(routine?.triggers.orEmpty(), TimeZone.getDefault().id)
            draft = draft.copy(schedule = result.draft.forMobileEditor())
            preview = result; checked = draft.schedule; loaded = true; error = null
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message ?: "Connect to this computer to load the schedule." }
    }
    // The host checks the schedule and describes when it runs.
    LaunchedEffect(draft.schedule, loaded, checkAttempt) {
        if (!loaded || checked == draft.schedule) return@LaunchedEffect
        val requested = draft.schedule
        preview = null; previewError = null; checked = null
        delay(300)
        try {
            val result = store.routineSchedule(requested)
            if (draft.schedule == requested) { preview = result; checked = requested }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { if (draft.schedule == requested) previewError = failure.message ?: "Couldn't check this schedule." }
    }
    val canSave = draft.name.isNotBlank() && draft.instruction.isNotBlank() && online && !busy && loaded && checked == draft.schedule && previewError == null
    val translate = translator()
    val options = buildList {
        if (routine != null && routine.keepsOriginal && routine.triggers.isNotEmpty()) add("keep" to routine.scheduleLine(translate))
        add("cron" to "Schedule"); add("webhook" to "Webhook")
    }
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ModalHeader(if (routine == null) "Set up a routine" else "Edit routine")
        // Three filled groups, as on the desktop: what it does, when it runs (the host's reading under it), how a run works.
        CompositionLocalProvider(LocalCardStyle provides CardStyle.Filled) {
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(24.dp)) {
            CardSection {
                row { PlainTextField(draft.name, { draft = draft.copy(name = it) }, Modifier.fillMaxWidth(), "Name", singleLine = true, style = Type.body.medium) }
                row {
                    PlainTextField(draft.instruction, { draft = draft.copy(instruction = it) }, Modifier.fillMaxWidth(),
                        "Describe what this bot should do each time it runs.", minLines = 3, maxLines = 8)
                }
            }
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                val schedule = draft.schedule
                fun change(edit: RoutineScheduleDraft) { draft = draft.copy(schedule = edit) }
                val current = preview.takeIf { checked == schedule }
                CardSection("When to run") {
                    row { SegmentedChoice(schedule.kind, options, { change(schedule.copy(kind = it)) }) }
                    if (!loaded) row { IconLabel("Loading schedule…", "clock", Palette.secondary, style = Type.body) }
                    else when (schedule.kind) {
                        "cron" -> {
                            row { ChipChoice(schedule.calendarStyle, routineRepeats, { change(schedule.repeating(it, current?.cronExpression)) }) }
                            when (schedule.calendarStyle) {
                                "hourly" -> row {
                                    ValueRow("At minute") { ChoicePicker(schedule.minute, MINUTES, { change(schedule.copy(minute = it)) }, label = "At minute") }
                                }
                                "daily", "weekdays" -> row { TimeRow(schedule) { change(it) } }
                                "weekly" -> {
                                    row { ChipChoice(schedule.weekday, weekdays(appLocale()), { change(schedule.copy(weekday = it)) }) }
                                    row { TimeRow(schedule) { change(it) } }
                                }
                                else -> row {
                                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                        PlainTextField(schedule.expression, { change(schedule.copy(expression = it)) }, Modifier.fillMaxWidth(), "0 9 * * 1-5",
                                            singleLine = true, style = Type.body.monospaced,
                                            keyboard = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false))
                                        Text("minute  hour  day  month  weekday", style = Type.caption.monospaced, color = Palette.tertiary)
                                    }
                                }
                            }
                            row(onClick = { choosingZone = true }) {
                                ValueRow("Time zone") {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                        Text(schedule.zone, style = Type.body, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                                        Text(TimeZones.offset(schedule.zone), style = Type.body, color = Palette.tertiary)
                                        Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
                                    }
                                }
                            }
                        }
                        "webhook" -> { if (routine?.hasWebhook == true) row { RoutineWebhookPanel(botId, routine.id, online, store) } }
                    }
                }
                if (loaded) Box(Modifier.padding(horizontal = 2.dp)) {
                    when (schedule.kind) {
                        "cron" -> SchedulePreview(current, previewError)
                        "webhook" -> { if (routine?.hasWebhook != true) Note("Runs each time something is posted to its URL. Save to get the URL and key.") }
                        else -> Note("Set up by the bot. Pick Schedule or Webhook to replace it.")
                    }
                }
            }
            CardSection("Run settings") {
                // Only from a host that has it (its hello says).
                if (state.routineFolders) row(onClick = { choosingFolder = true }) { FolderRow(draft.folder) { draft = draft.copy(folder = null) } }
                row {
                    ValueRow("Timeout") {
                        ChoicePicker(draft.timeoutSeconds.toLongOrNull() ?: 3600L,
                            routineTimeoutChoices(draft.timeoutSeconds.toLongOrNull()).map { it to timeoutWords(it.toString(), appLocale()) },
                            { draft = draft.copy(timeoutSeconds = it.toString()) }, label = "Timeout")
                    }
                }
            }
        }
        }
        // The footer: what keeps it from saving, the routine's own actions, then Save.
        Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 36.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (previewError != null) LinkButton("Check schedule again", enabled = online) { checkAttempt++ }
            if (!loaded && error != null) LinkButton("Retry loading schedule") { loadAttempt++ }
            if (draft.schedule.kind != "cron") previewError?.let { Text(it, style = Type.caption, color = Palette.danger) }
            error?.let { IconLabel(it, "exclamationmark.circle", Palette.danger, style = Type.callout) }
            if (!online) IconLabel("Connect to this computer to save your routine.", "wifi.slash", Palette.danger, style = Type.caption)
            if (loaded && online && (draft.name.isBlank() || draft.instruction.isBlank()))
                Text(tr("Enter a name and instruction above to save."), style = Type.caption, color = Palette.secondary)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                if (routine != null) {
                    IconButton("Delete routine", "trash") { confirmDelete = true }
                    IconButton(if (started) "Started" else "Test run", if (started) "checkmark" else "play.circle", enabled = !started && online) {
                        store.routineAction(botId, routine.id, "runRoutine") { started = true }
                    }
                }
                PrimaryButton({ store.saveRoutine(botId, draft) { saved(it) } }, Modifier.weight(1f), canSave) {
                    Row(Modifier.heightIn(min = 26.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (busy) Spinner(color = Palette.onAccent)
                        Text(tr(if (busy) "Saving…" else if (routine == null) "Create routine" else "Save changes"))
                    }
                }
            }
        }
    }
    CodyncDialog("Delete routine?", confirmDelete, { confirmDelete = false }, "This deletes the routine and stops its future runs. This can't be undone.") {
        listOf(DialogAction("Delete routine", destructive = true) { routine?.let { store.routineAction(botId, it.id, "deleteRoutine") { saved(null) } } })
    }
    CodyncSheet(choosingFolder, { choosingFolder = false }) {
        FolderPicker(draft.folder ?: state.home.ifEmpty { null }, online, state.computerName,
            store::listDirs, store::selectWorkspace) { draft = draft.copy(folder = it); choosingFolder = false }
    }
    CodyncSheet(choosingZone, { choosingZone = false }) {
        ZonePicker(draft.schedule.zone) { draft = draft.copy(schedule = draft.schedule.copy(zone = it)); choosingZone = false }
    }
}

/** A timeout's seconds in words in `locale` ([RoutineDraft.timeoutParts]); anything else stays as typed plus "s". */
private fun timeoutWords(seconds: String, locale: Locale): String {
    val (amount, unit) = RoutineDraft(timeoutSeconds = seconds).timeoutParts ?: return "${seconds}s"
    val measure = when (unit) { TimeoutUnit.Hour -> MeasureUnit.HOUR; TimeoutUnit.Minute -> MeasureUnit.MINUTE; TimeoutUnit.Second -> MeasureUnit.SECOND }
    return MeasureFormat.getInstance(locale, MeasureFormat.FormatWidth.WIDE).format(Measure(amount, measure))
}

private fun Int.twoDigits() = toString().padStart(2, '0')
private val HOURS = (0..23).map { it to it.twoDigits() }
private val MINUTES = (0..59).map { it to it.twoDigits() }
/** Monday first, short names in `locale`; the host counts 0 = Sunday … 6 = Saturday, like cron. */
private fun weekdays(locale: Locale): List<Pair<Int, String>> {
    val names = DateFormatSymbols.getInstance(locale).shortWeekdays // 1 = Sunday … 7 = Saturday
    return listOf(1, 2, 3, 4, 5, 6, 0).map { it to names[it + 1] }
}

/** "At": the hour and minute a daily, weekday or weekly schedule runs. */
@Composable private fun TimeRow(schedule: RoutineScheduleDraft, change: (RoutineScheduleDraft) -> Unit) = ValueRow("At") {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        ChoicePicker(schedule.hour, HOURS, { change(schedule.copy(hour = it)) }, label = "Hour")
        Text(":", style = Type.body, color = Palette.secondary)
        ChoicePicker(schedule.minute, MINUTES, { change(schedule.copy(minute = it)) }, label = "Minute")
    }
}

/** Under the schedule's group: the host's sentence and the next run, or why it can't read it. */
@Composable private fun SchedulePreview(preview: RoutineSchedulePreview?, error: String?) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        when {
            error != null -> Text(tr(error), style = Type.caption, color = Palette.danger)
            preview != null -> {
                Text(tr(preview.summary), style = Type.subheadline.medium, color = Palette.text)
                preview.nextRunAt?.let {
                    val whenText = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, appLocale()).format(Date(it))
                    Text(tr("Next {when}").replace("{when}", whenText), style = Type.caption, color = Palette.tertiary)
                }
                preview.warning?.let { Text(tr(it), style = Type.caption, color = Palette.secondary) }
            }
            // While the host reads it: the same height, so the page doesn't jump.
            else -> Text(" ", style = Type.subheadline)
        }
    }
}

/** The routine's run folder: its name (its path, or the note, under the label), or "Bot's folder"; the x puts it back. */
@Composable private fun FolderRow(folder: String?, clear: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        ValueRow("Folder", Modifier.weight(1f), detail = folder ?: "Each run works here in a thread of its own.") {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(folder?.let(::folderName) ?: tr("Bot's folder"), style = Type.body, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
            }
        }
        if (folder != null) IconButton("Use the bot's folder", "xmark.circle", Modifier.offset(x = 8.dp), action = clear)
    }
}

@Composable private fun Note(text: String) = Text(tr(text), style = Type.caption, color = Palette.secondary)

/** A saved webhook routine's address and key: copy either, reveal or replace the key (iOS `RoutineWebhookPanel`). */
@Composable private fun RoutineWebhookPanel(botId: String, id: String, online: Boolean, store: AppStore) {
    var webhook by remember(id) { mutableStateOf<RoutineWebhook?>(null) }
    var showKey by remember(id) { mutableStateOf(false) }
    var confirm by remember(id) { mutableStateOf(false) }
    var rotating by remember(id) { mutableStateOf(false) }
    var error by remember(id) { mutableStateOf<String?>(null) }
    var copied by remember(id) { mutableStateOf<String?>(null) }
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    suspend fun load(rotate: Boolean) {
        rotating = rotate
        try {
            webhook = store.routineWebhook(botId, id, rotate); error = null
            if (rotate) { copied = null; showKey = true }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message ?: "Connect to this computer to see the webhook." }
        finally { rotating = false }
    }
    LaunchedEffect(id) { load(false) }
    fun copy(field: String, value: RoutineWebhook) = scope.launch {
        val clip = ClipData.newPlainText("Routine $field", if (field == "key") value.key else value.url ?: value.localUrl)
        // Keys stay out of the clipboard preview.
        if (field == "key" && Build.VERSION.SDK_INT >= 33) clip.description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
        clipboard.setClipEntry(ClipEntry(clip)); copied = field
    }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        val value = webhook
        when {
            value != null -> {
                WebhookValue(if (value.url == null) "Local URL" else "URL", value.url ?: value.localUrl) {
                    IconButton(if (copied == "url") "Copied" else "Copy", if (copied == "url") "checkmark" else "doc.on.doc") { copy("url", value) }
                }
                Hairline()
                WebhookValue("Key", if (showKey) value.key else "•".repeat(16)) {
                    IconButton(if (showKey) "Hide key" else "Show key", if (showKey) "eye.slash" else "eye") { showKey = !showKey }
                    IconButton("Replace key", "arrow.triangle.2.circlepath", enabled = !rotating && online) { confirm = true }
                    IconButton(if (copied == "key") "Copied" else "Copy", if (copied == "key") "checkmark" else "doc.on.doc") { copy("key", value) }
                }
                Note(if (value.url == null && value.needsAccount) "This computer isn't in an account, so only it can send to this address. Add it to your account for a public one."
                    else if (value.url == null) "The Codync cloud is off, so only this computer can send to it."
                    else "POST with Authorization: Bearer <key>. For GitHub, use content type application/json and the key as the secret. " +
                        "Deliveries wait up to 72 hours while this computer is off. They pass through the Codync cloud, which can read them.")
            }
            error != null -> Text(tr(error.orEmpty()), style = Type.caption, color = Palette.danger)
            else -> Note("Loading webhook…")
        }
    }
    CodyncDialog("Replace the key?", confirm, { confirm = false }, "Senders using the current key stop working until they get the new one.") {
        listOf(DialogAction("Replace key", destructive = true) { scope.launch { load(true) } })
    }
}

/** A row of the trigger's group: its label over the selectable monospaced value, then its buttons. */
@Composable private fun WebhookValue(label: String, text: String, buttons: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth().offset(x = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(tr(label), style = Type.caption, color = Palette.tertiary)
            SelectionContainer { Text(text, style = Type.footnote.monospaced, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.MiddleEllipsis) }
        }
        buttons()
    }
}
