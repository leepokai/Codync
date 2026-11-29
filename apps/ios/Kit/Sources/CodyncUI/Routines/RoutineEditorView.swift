import CodyncKit
import SwiftUI

struct RoutineEditorView: View {
    let botId: String
    let routine: Routine?
    /// Called after a save (the routine) or a delete (nil).
    let saved: (Routine?) -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.locale) private var locale
    @State private var name = ""
    @State private var instruction = ""
    @State private var schedule = RoutineScheduleDraft()
    @State private var timeout = "3600"
    @State private var busy = false
    @State private var error: String?
    @State private var loaded = false
    @State private var preview: RoutineSchedulePreview?
    @State private var previewError: String?
    @State private var checkedSchedule: RoutineScheduleDraft?
    @State private var confirmDelete = false
    @State private var started = false
    @State private var pickingZone = false
    /// Where its runs work; nil = the bot's folder.
    @State private var folder: String?
    @State private var pickingFolder = false
    /// Any text field is being edited; cleared on save so nothing sits under the keyboard.
    @FocusState private var typing: Bool

    /// Schedule or webhook, as in Claude Code routines. Anything else the bot set up
    /// (a one-off time, an interval, events, several triggers) stays as it is until replaced.
    private var options: [(String, String)] {
        var values = [("cron", "Schedule"), ("webhook", "Webhook")]
        if let routine, keepsOriginal {
            values.insert(("keep", routine.scheduleLine), at: 0)
        }
        return values
    }

    private var keepsOriginal: Bool {
        guard let routine, routine.triggers.count == 1 else { return routine != nil && !(routine?.triggers.isEmpty ?? true) }
        return !["cron", "webhook"].contains(routine.triggers[0].type)
    }

    private var canSave: Bool {
        !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty &&
        !instruction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !model.isOffline && !busy &&
        loaded && checkedSchedule == schedule && previewError == nil
    }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(routine == nil ? "Set up a routine" : "Edit routine")
            ScrollView { form }
                .scrollDismissesKeyboard(.interactively)
                .disabled(busy || !loaded)
            footer
        }
        .font(.body)
        .foregroundStyle(Palette.text)
        // Filled groups, as in every sheet's form (the details page under it draws its sections outlined).
        .environment(\.cardStyle, .filled)
        // One surface from the header down, as on every sheet.
        .background(Palette.background)
        .codyncDialog("Delete routine?", isPresented: $confirmDelete, message: "This deletes the routine and stops its future runs. This can't be undone.") {
            [DialogAction("Delete routine", destructive: true) {
                guard let routine else { return }
                Task {
                    do {
                        try await model.client?.routineAction("deleteRoutine", botId: botId, id: routine.id)
                        saved(nil)
                    } catch { self.error = error.localizedDescription }
                }
            }]
        }
        .codyncSheet(isPresented: $pickingZone) {
            TimeZonePicker(selection: schedule.zone) {
                schedule.zone = $0
                pickingZone = false
            }
        }
        .codyncSheet(isPresented: $pickingFolder) {
            FolderPicker(start: folder ?? model.hello?.home) {
                folder = $0
                pickingFolder = false
            }
        }
        .task {
            if let routine {
                name = routine.name
                instruction = routine.instruction
                folder = routine.folder
                timeout = String(routine.timeoutSeconds ?? 3600)
            }
            await loadSchedule()
        }
        .task(id: schedule) {
            guard loaded else { return }
            do { try await Task.sleep(for: .milliseconds(300)) }
            catch { return }
            await checkSchedule()
        }
    }

    /// Three groups, as on the desktop: what it does, when it runs (with the host's reading of it under the group),
    /// and how a run works.
    private var form: some View {
        VStack(alignment: .leading, spacing: 24) {
            CardSection {
                TextField("Name", text: $name, prompt: Text(L10n.tr("Name")).foregroundStyle(Palette.tertiary))
                    .textFieldStyle(.plain).font(.body.weight(.medium)).focused($typing)
                TextField("Instruction", text: $instruction,
                          prompt: Text(L10n.tr("Describe what this bot should do each time it runs.")).foregroundStyle(Palette.tertiary),
                          axis: .vertical)
                    .textFieldStyle(.plain).lineLimit(3...8).focused($typing)
            }
            VStack(alignment: .leading, spacing: 10) {
                CardSection("When to run") {
                    SegmentedChoice(selection: $schedule.kind, options: options.map { (id: $0.0, label: $0.1) })
                    if loaded { triggerRows }
                    else { Label(L10n.tr("Loading schedule…"), systemImage: "clock").foregroundStyle(Palette.secondary) }
                }
                if loaded { triggerNote.padding(.horizontal, 2) }
            }
            CardSection("Run settings") {
                if model.hello?.routineFolder == true { folderRow }
                ValueRow("Timeout") {
                    ChoicePicker(selection: Binding(get: { Int(timeout) ?? 3600 }, set: { timeout = String($0) }),
                                 options: Routine.timeoutChoices(current: Int(timeout)).map {
                                     (id: $0, label: Routine.timeoutText(String($0), locale: locale))
                                 })
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 4)
        .padding(.bottom, 20)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The folder its runs work in, each in a thread of its own: the bot's own unless one is chosen.
    private var folderRow: some View {
        HStack(spacing: 8) {
            Button { pickingFolder = true } label: {
                ValueRow("Folder", detail: folder ?? "Each run works here in a thread of its own.") {
                    HStack(spacing: 6) {
                        Text(folder?.folderName ?? L10n.tr("Bot's folder")).lineLimit(1)
                        Image(systemName: "chevron.right").font(.caption2.weight(.semibold)).foregroundStyle(Palette.tertiary)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(folder ?? L10n.tr("Bot's folder"))
            if folder != nil {
                IconButton("Use the bot's folder", systemImage: "xmark.circle") {
                    withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { folder = nil }
                }
                .padding(.trailing, -8)
                .transition(.opacity)
            }
        }
    }

    private func checkSchedule() async {
        let requested = schedule
        preview = nil
        previewError = nil
        checkedSchedule = nil
        do {
            guard let client = model.client else { throw URLError(.notConnectedToInternet) }
            let result = try await client.routineSchedule(draft: requested)
            try Task.checkCancellation()
            guard schedule == requested else { return }
            preview = result
            checkedSchedule = requested
        } catch {
            guard !Task.isCancelled, schedule == requested else { return }
            previewError = error.localizedDescription
        }
    }

    private func loadSchedule() async {
        guard let client = model.client else { error = "Connect to this computer to load the schedule."; return }
        do {
            let result = try await client.routineSchedule(triggers: routine?.triggers ?? [], timeZone: TimeZone.current.identifier)
            schedule = result.draft.forMobileEditor()
            preview = result
            checkedSchedule = result.draft
            loaded = true
            error = nil
        } catch { self.error = error.localizedDescription }
    }

    /// The group's rows for the chosen trigger: a schedule's fields, or a saved webhook's address and key.
    @ViewBuilder private var triggerRows: some View {
        switch schedule.kind {
        case "cron":
            ChipChoice(selection: Binding(get: { schedule.calendarStyle }, set: { selectFrequency($0) }),
                       options: RoutineScheduleDraft.repeatChoices)
            switch schedule.calendarStyle {
            case "hourly":
                ValueRow("At minute") {
                    ChoicePicker(selection: $schedule.minute, options: (0..<60).map { (id: $0, label: String(format: ":%02d", $0)) })
                }
            case "daily", "weekdays":
                timeRow
            case "weekly":
                ChipChoice(selection: $schedule.weekday, options: weekdays)
                timeRow
            default:
                cronRow
            }
            zoneRow
        case "webhook":
            if let routine, routine.triggers.contains(where: { $0.type == "webhook" || $0.type == "event" }) {
                RoutineWebhookPanel(botId: botId, routineId: routine.id)
            }
        default:
            EmptyView()
        }
    }

    /// Under the group: the host's reading of the schedule and its next run, or what a webhook or a kept trigger does.
    @ViewBuilder private var triggerNote: some View {
        switch schedule.kind {
        case "cron":
            schedulePreview
        case "webhook":
            if routine?.triggers.contains(where: { $0.type == "webhook" || $0.type == "event" }) != true {
                note("Runs each time something is posted to its URL. Save to get the URL and key.")
            }
        default:
            note("Set up by the bot. Pick Schedule or Webhook to replace it.")
        }
    }

    private func note(_ text: String) -> some View {
        Text(L10n.tr(text)).font(.caption).foregroundStyle(Palette.secondary).fixedSize(horizontal: false, vertical: true)
    }

    /// Monday first, in the app's language; the host counts 0 = Sunday … 6 = Saturday, like cron.
    private var weekdays: [(id: Int, label: String)] {
        var calendar = Calendar.current
        calendar.locale = locale
        return [1, 2, 3, 4, 5, 6, 0].map { (id: $0, label: calendar.shortStandaloneWeekdaySymbols[$0]) }
    }

    private var timeRow: some View {
        ValueRow("At") {
            DatePicker("At", selection: $schedule.timeOfDay, displayedComponents: .hourAndMinute)
                .labelsHidden()
                .environment(\.timeZone, .gmt)
        }
    }

    /// Custom starts from the cron the host compiled for the checked choice it replaces.
    private func selectFrequency(_ style: String) {
        let compiled = checkedSchedule == schedule ? preview?.cronExpression : nil
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { schedule = schedule.repeating(style, compiled: compiled) }
    }

    /// Cron written directly, with its five fields' order under it.
    private var cronRow: some View {
        VStack(alignment: .leading, spacing: 6) {
            TextField("Cron", text: $schedule.expression, prompt: Text(verbatim: "0 9 * * 1-5").foregroundStyle(Palette.tertiary))
                .textFieldStyle(.plain).font(.body.monospaced()).autocorrectionDisabled().plainTextInput().focused($typing)
            Text(L10n.tr("minute  hour  day  month  weekday")).font(.caption.monospaced()).foregroundStyle(Palette.tertiary)
        }
    }

    private var zoneRow: some View {
        Button { pickingZone = true } label: {
            ValueRow("Time zone") {
                HStack(spacing: 6) {
                    Text(schedule.zone).lineLimit(1).truncationMode(.middle)
                    Text(TimeZones.offset(schedule.zone)).foregroundStyle(Palette.tertiary)
                    Image(systemName: "chevron.right").font(.caption2.weight(.semibold)).foregroundStyle(Palette.tertiary)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    /// The sentence, then the next run, under the group — or why the host can't read it.
    @ViewBuilder private var schedulePreview: some View {
        let preview = checkedSchedule == schedule ? preview : nil
        if let previewError {
            Text(previewError).font(.caption).foregroundStyle(Palette.danger)
                .fixedSize(horizontal: false, vertical: true)
        } else if let preview {
            VStack(alignment: .leading, spacing: 2) {
                Text(L10n.tr(preview.summary)).font(.subheadline.weight(.medium)).foregroundStyle(Palette.text)
                if let next = preview.nextRunAt {
                    Text(scheduleNextLine(next)).font(.caption).monospacedDigit().foregroundStyle(Palette.tertiary)
                }
                if let warning = preview.warning {
                    Text(warning).font(.caption).foregroundStyle(Palette.secondary)
                }
            }
            .accessibilityElement(children: .combine)
        } else {
            // While the host reads it: the same height, so the page doesn't jump.
            Text(verbatim: " ").font(.subheadline)
        }
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: 12) {
            if previewError != nil {
                Button(L10n.tr("Check schedule again")) { Task { await checkSchedule() } }
                    .buttonStyle(.plain).disabled(model.isOffline)
            }
            if !loaded, error != nil {
                Button(L10n.tr("Retry loading schedule")) { Task { await loadSchedule() } }.buttonStyle(.plain)
            }
            if schedule.kind != "cron", let previewError {
                Text(previewError).font(.caption).foregroundStyle(Palette.danger)
            }
            if let error {
                Label(error, systemImage: "exclamationmark.circle")
                    .font(.callout).foregroundStyle(Palette.danger).textSelection(.enabled)
            }
            if model.isOffline {
                Label(L10n.tr("Connect to this computer to save your routine."), systemImage: "wifi.slash")
                    .font(.caption).foregroundStyle(Palette.danger)
            }
            if loaded, !model.isOffline,
               name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ||
               instruction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Text(L10n.tr("Enter a name and instruction above to save."))
                    .font(.caption).foregroundStyle(Palette.secondary)
            }
            HStack(spacing: 16) { routineActions; saveButton }
        }
        .padding(.horizontal, 16)
        .padding(.top, 12)
        .padding(.bottom, 28)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.background)
    }

    /// An existing routine's own actions: delete and run it now.
    @ViewBuilder private var routineActions: some View {
        if let routine {
            IconButton("Delete routine", systemImage: "trash") { confirmDelete = true }
            IconButton(started ? "Started" : "Test run", systemImage: started ? "checkmark" : "play.circle") {
                Task {
                    do {
                        try await model.client?.routineAction("runRoutine", botId: botId, id: routine.id)
                        withAnimation(Motion.reduced(Motion.hover, reduceMotion)) { started = true }
                    } catch { self.error = error.localizedDescription }
                }
            }
            .disabled(started || model.isOffline)
        }
    }

    private var saveButton: some View {
        Button(action: save) {
            HStack(spacing: 8) {
                if busy { Spinner() }
                Text(L10n.tr(busy ? "Saving…" : routine == nil ? "Create routine" : "Save changes"))
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, minHeight: 26)
        }
        .buttonStyle(.primary)
        .disabled(!canSave)
        .keyboardShortcut("s", modifiers: .command)
    }

    private func save() {
        guard let client = model.client, canSave else { return }
        // Saving ends editing (a new webhook routine stays open on its URL and key, not under the keyboard).
        typing = false
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                let result = try await client.saveRoutine(botId: botId, id: routine?.id, name: name,
                    instruction: instruction, schedule: schedule, timeoutSeconds: timeout,
                    folder: folder)
                saved(result)
            } catch { self.error = error.localizedDescription }
        }
    }
}

extension RoutineScheduleDraft {
    /// The editor's line. The host's cron sentence stays English, so this uses the same words as the fields.
    var spoken: String {
        let time = String(format: "%02d:%02d", hour, minute)
        let minuteText = String(format: "%02d", minute)
        switch calendarStyle {
        case "hourly": return "\(L10n.tr("Hourly")) · :\(minuteText) · \(zone)"
        case "daily": return "\(L10n.tr("Daily")) · \(time) · \(zone)"
        case "weekdays": return "\(L10n.tr("Weekdays")) · \(time) · \(zone)"
        case "weekly":
            let names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
            let day = names.indices.contains(weekday) ? L10n.tr(names[weekday]) : L10n.tr("Mon")
            return "\(L10n.tr("Weekly")) · \(day) · \(time) · \(zone)"
        default:
            let written = expression.trimmingCharacters(in: .whitespacesAndNewlines)
            return written.isEmpty ? zone : "\(written) · \(zone)"
        }
    }
}

func scheduleNextLine(_ at: Int64) -> String {
    let when = Date(milliseconds: at).formatted(date: .abbreviated, time: .shortened)
    return L10n.tr("Next {when}").replacingOccurrences(of: "{when}", with: when)
}
