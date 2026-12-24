package com.codync.android

import android.icu.text.MeasureFormat
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.LinkState
import com.codync.android.core.Routine
import com.codync.android.core.RoutineDraft
import com.codync.android.core.RoutineScheduleDraft
import com.codync.android.core.RoutineSchedulePreview
import com.codync.android.core.TimeZones
import com.codync.android.core.TimeoutUnit
import com.codync.android.core.folderName
import com.codync.android.core.routineRepeats
import com.codync.android.core.routineTimeoutChoices
import com.codync.android.design.*
import java.text.DateFormat
import java.text.DateFormatSymbols
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay

/** Set up or edit one routine (iOS `RoutineEditorView`); `saved` gets the routine, or null once it's deleted. */
@Composable internal fun RoutineEditor(botId: String, routine: Routine?, state: AppState, store: AppStore, saved: (Routine?) -> Unit) {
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
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(start = Space.s16, end = Space.s16, top = Space.s4, bottom = Space.s20),
            verticalArrangement = Arrangement.spacedBy(Space.s24)) {
            CardSection {
                row { PlainTextField(draft.name, { draft = draft.copy(name = it) }, Modifier.fillMaxWidth(), "Name", singleLine = true, style = Type.body.medium) }
                row {
                    PlainTextField(draft.instruction, { draft = draft.copy(instruction = it) }, Modifier.fillMaxWidth(),
                        "Describe what this bot should do each time it runs.", minLines = 3, maxLines = 8)
                }
            }
            Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
                val schedule = draft.schedule
                val current = preview.takeIf { checked == schedule }
                CardSection("When to run") {
                    row { SegmentedChoice(schedule.kind, options, { draft = draft.copy(schedule = schedule.copy(kind = it)) }) }
                    if (!loaded) row { IconLabel("Loading schedule…", "clock", Palette.secondary, style = Type.body) }
                    else triggerRows(schedule, current, { draft = draft.copy(schedule = it) }, { choosingZone = true }) {
                        if (routine?.hasWebhook == true) row { RoutineWebhookPanel(botId, routine.id, online, store) }
                    }
                }
                if (loaded) Box(Modifier.padding(horizontal = Space.s2)) { TriggerNote(schedule.kind, routine, current, previewError) }
            }
            // The folder row only from a host that has it (its hello says).
            RunSettings(draft.folder, state.routineFolders, draft.timeoutSeconds.toLongOrNull() ?: 3600L, routine?.timeoutSeconds?.toLong(),
                { draft = draft.copy(timeoutSeconds = it.toString()) }, { choosingFolder = true }) { draft = draft.copy(folder = null) }
        }
        }
        // The footer: what keeps it from saving, the routine's own actions, then Save.
        Column(Modifier.fillMaxWidth().padding(start = Space.s16, end = Space.s16, top = Space.s12, bottom = Space.s24), verticalArrangement = Arrangement.spacedBy(Space.s12)) {
            if (previewError != null) LinkButton("Check schedule again", enabled = online) { checkAttempt++ }
            if (!loaded && error != null) LinkButton("Retry loading schedule") { loadAttempt++ }
            if (draft.schedule.kind != "cron") previewError?.let { Text(tr(it), style = Type.caption, color = Palette.danger) }
            error?.let { IconLabel(it, "exclamationmark.circle", Palette.danger, style = Type.callout) }
            if (!online) IconLabel("Connect to this computer to save your routine.", "wifi.slash", Palette.danger, style = Type.caption)
            if (loaded && online && (draft.name.isBlank() || draft.instruction.isBlank()))
                Text(tr("Enter a name and instruction above to save."), style = Type.caption, color = Palette.secondary)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s16)) {
                if (routine != null) {
                    IconButton("Delete routine", "trash") { confirmDelete = true }
                    IconButton(if (started) "Started" else "Test run", if (started) "checkmark" else "play.circle", enabled = !started && online) {
                        store.routineAction(botId, routine.id, "runRoutine") { started = true }
                    }
                }
                PrimaryButton({ store.saveRoutine(botId, draft) { saved(it) } }, Modifier.weight(1f), canSave) {
                    Row(Modifier.heightIn(min = 26.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                        if (busy) Spinner(color = Palette.onAccent)
                        Text(tr(if (busy) "Saving…" else if (routine == null) "Create routine" else "Save changes"))
                    }
                }
            }
        }
    }
    ConfirmationDialog("Delete routine?", confirmDelete, { confirmDelete = false }, "This deletes the routine and stops its future runs. This can't be undone.") {
        listOf(DialogAction("Delete routine", destructive = true) { routine?.let { store.routineAction(botId, it.id, "deleteRoutine") { saved(null) } } })
    }
    CodyncSheet(choosingFolder, { choosingFolder = false }) {
        FolderPicker(draft.folder ?: state.home.ifEmpty { null }, online, state.hostName,
            store::listDirs, store::selectWorkspace) { draft = draft.copy(folder = it); choosingFolder = false }
    }
    CodyncSheet(choosingZone, { choosingZone = false }) {
        ZonePicker(draft.schedule.zone) { draft = draft.copy(schedule = draft.schedule.copy(zone = it)); choosingZone = false }
    }
}

/** The "When to run" group's rows for the chosen trigger: a schedule's fields, or (`webhook`) a saved webhook's address and key. */
private fun CardRows.triggerRows(schedule: RoutineScheduleDraft, current: RoutineSchedulePreview?, change: (RoutineScheduleDraft) -> Unit,
    openZone: () -> Unit, webhook: CardRows.() -> Unit) {
    when (schedule.kind) {
        "cron" -> {
            row { ChipChoice(schedule.calendarStyle, routineRepeats, { change(schedule.repeating(it, current?.cronExpression)) }) }
            when (schedule.calendarStyle) {
                "hourly" -> row {
                    ValueRow("At minute") { ChoicePicker(schedule.minute, MINUTES, { change(schedule.copy(minute = it)) }, label = "At minute") }
                }
                "daily", "weekdays" -> row { TimeRow(schedule, change) }
                "weekly" -> {
                    row { ChipChoice(schedule.weekday, weekdays(appLocale()), { change(schedule.copy(weekday = it)) }) }
                    row { TimeRow(schedule, change) }
                }
                else -> row { CronField(schedule, change) }
            }
            row(onClick = openZone) {
                ValueRow("Time zone") {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                        // The zone's name is what gives way on a narrow phone, not its offset or the chevron.
                        Text(schedule.zone, Modifier.weight(1f, fill = false), style = Type.body, color = Palette.secondary, maxLines = 1,
                            overflow = TextOverflow.MiddleEllipsis)
                        Text(TimeZones.offset(schedule.zone), style = Type.body, color = Palette.tertiary, maxLines = 1, softWrap = false)
                        Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
                    }
                }
            }
        }
        "webhook" -> webhook()
    }
}

/** Cron written directly, with its five fields' order under it. */
@Composable private fun CronField(schedule: RoutineScheduleDraft, change: (RoutineScheduleDraft) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Space.s6)) {
        PlainTextField(schedule.expression, { change(schedule.copy(expression = it)) }, Modifier.fillMaxWidth(), "0 9 * * 1-5",
            singleLine = true, style = Type.body.monospaced,
            keyboard = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false))
        Text(tr("minute  hour  day  month  weekday"), style = Type.caption.monospaced, color = Palette.tertiary)
    }
}

/** Under the "When to run" group: the host's reading of the schedule, or what a webhook or a kept trigger does. */
@Composable private fun TriggerNote(kind: String, routine: Routine?, preview: RoutineSchedulePreview?, error: String?) {
    when (kind) {
        "cron" -> SchedulePreview(preview, error)
        "webhook" -> { if (routine?.hasWebhook != true) RoutineNote("Runs each time something is posted to its URL. Save to get the URL and key.") }
        else -> RoutineNote("Set up by the bot. Pick Schedule or Webhook to replace it.")
    }
}

/**
 * How a run works: its folder (when `showsFolder`) and its time limit. `saved` is the routine's own timeout, offered
 * among the durations so picking another one can be undone.
 */
@Composable private fun RunSettings(folder: String?, showsFolder: Boolean, timeout: Long, saved: Long?, changeTimeout: (Long) -> Unit, openFolder: () -> Unit,
    clearFolder: () -> Unit) {
    CardSection("Run settings") {
        if (showsFolder) row(onClick = openFolder) { FolderRow(folder, clearFolder) }
        row {
            ValueRow("Timeout") {
                ChoicePicker(timeout, routineTimeoutChoices(saved).map { it to timeoutWords(it.toString(), appLocale()) }, changeTimeout, label = "Timeout")
            }
        }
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
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        ChoicePicker(schedule.hour, HOURS, { change(schedule.copy(hour = it)) }, label = "Hour")
        Text(":", style = Type.body, color = Palette.secondary)
        ChoicePicker(schedule.minute, MINUTES, { change(schedule.copy(minute = it)) }, label = "Minute")
    }
}

/** Under the schedule's group: the host's sentence and the next run, or why it can't read it. */
@Composable private fun SchedulePreview(preview: RoutineSchedulePreview?, error: String?) {
    Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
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
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        ValueRow("Folder", Modifier.weight(1f), detail = folder ?: "Each run works here in a thread of its own.") {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                Text(folder?.let(::folderName) ?: tr("Bot's folder"), Modifier.weight(1f, fill = false), style = Type.body, color = Palette.secondary,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
            }
        }
        if (folder != null) IconButton("Use the bot's folder", "xmark.circle", Modifier.offset(x = 8.dp), action = clear)
    }
}

/** A line under a routine's group, or in its webhook rows. */
@Composable internal fun RoutineNote(text: String) = Text(tr(text), style = Type.caption, color = Palette.secondary)
