import CodyncKit
import SwiftUI

/// What a bot does later (the follow-ups it set) and its routines; a routine's row opens its editor.
struct RoutinesView: View {
    let botId: String
    var initialId: String?
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.locale) private var locale
    @State private var routines: [Routine] = []
    @State private var runs: [RoutineRun] = []
    @State private var followUps: [FollowUp] = []
    /// The open editor: on a routine, or (`routineId` nil) setting up a new one.
    @State private var editing: EditorTarget?
    @State private var loaded = false
    @State private var busy = false
    @State private var error: String?
    @State private var loadError: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s32) {
            if !followUps.isEmpty {
                VStack(alignment: .leading, spacing: Space.s10) {
                    heading("Later")
                    ForEach(followUps) { followUp in
                        row(followUp).outlinedCard(vertical: 0, dashed: true)
                    }
                }
                .transition(.opacity)
            }
            VStack(alignment: .leading, spacing: Space.s10) {
                listing
                if let loadError { Text(L10n.tr(loadError)).font(.caption).foregroundStyle(Palette.danger).padding(.horizontal, Space.s2) }
                if let error {
                    Text(L10n.tr(error)).font(.caption).foregroundStyle(Palette.danger).textSelection(.enabled).padding(.horizontal, Space.s2)
                }
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: followUps.isEmpty)
        .foregroundStyle(Palette.text)
        .onChange(of: initialId) { _, id in
            if let id { open(id) }
        }
        .task(id: botId) {
            if let initialId { open(initialId) }
            repeat {
                await load()
                do { try await Task.sleep(for: .seconds(3)) } catch { break }
            } while !Task.isCancelled
        }
        // Item-based, so the editor always gets the routine it was opened on; it opens once that routine is listed.
        .codyncSheet(item: Binding(get: { editing.flatMap { $0.isReady(in: routines) ? $0 : nil } }, set: { editing = $0 })) { target in
            RoutineEditorView(botId: botId, routine: routines.first { $0.id == target.routineId }) { saved in
                if let i = routines.firstIndex(where: { $0.id == saved?.id }), let saved { routines[i] = saved }
                else if let saved { routines.append(saved) }
                // A new webhook routine stays open: its URL and key exist only now.
                if target.routineId == nil, let saved, saved.hasWebhook {
                    editing = EditorTarget(id: target.id, routineId: saved.id)
                } else {
                    animate { editing = nil }
                }
                Task { await load() }
            }
            // The list is part of bot details; a routine's editor is the routines screen, as on the desktop.
            .tracked(.screenViewed(.routines))
        }
    }

    private func heading(_ title: String) -> some View {
        Text(L10n.tr(title))
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(Palette.text)
            .padding(.leading, Space.s2)
            .accessibilityAddTraits(.isHeader)
    }

    /// One group, like the page's other sections: a row per routine, or the one line that says how to get one.
    @ViewBuilder private var listing: some View {
        if routines.isEmpty {
            CardSection("Routines", footer: loaded ? "No routines yet. Ask the bot for one, or set it up yourself with +." : "Loading routines…") {
            } accessory: { addButton }
        } else {
            CardSection("Routines") {
                ForEach(routines) { row($0) }
            } accessory: { addButton }
        }
    }

    private var addButton: some View {
        IconButton("Set up a routine", systemImage: "plus") { open(nil) }
            .disabled(model.isOffline)
            .padding(.vertical, -Space.s8)
    }

    private func row(_ routine: Routine) -> some View {
        HStack(spacing: Space.s12) {
            Button { open(routine.id) } label: {
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(routine.name).foregroundStyle(Palette.text).lineLimit(1)
                    Text(summary(routine))
                        .font(.caption)
                        .foregroundStyle(routine.lastError == nil && routine.needsSetup == nil ? Palette.tertiary : Palette.danger)
                        .lineLimit(1)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            Toggle(isOn: Binding(get: { routine.enabled }, set: { action("setRoutineEnabled", routine, enabled: $0) })) { EmptyView() }
                .toggleStyle(.codync)
                .fixedSize() // text-fit-ok: a switch alone
                .accessibilityLabel(routine.name)
                .disabled(busy || model.isOffline)
        }
    }

    /// A follow-up is the bot's own one-off, not a standing routine: a clock, when it happens, and a way to drop it.
    private func row(_ followUp: FollowUp) -> some View {
        HStack(alignment: .top, spacing: Space.s10) {
            Image(systemName: "clock")
                .font(.system(size: 13))
                .foregroundStyle(Palette.secondary)
                .padding(.top, Space.s12)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(followUp.note).foregroundStyle(Palette.text).lineLimit(2)
                Text(followUp.line(locale: locale)).font(.caption).monospacedDigit().foregroundStyle(Palette.secondary)
            }
            .padding(.vertical, Space.s10)
            .frame(maxWidth: .infinity, alignment: .leading)
            IconButton("Cancel follow-up", systemImage: "xmark") { cancel(followUp) }
                .disabled(busy || model.isOffline)
                .padding(.top, Space.s2)
                .padding(.trailing, -Space.s6)
        }
    }

    /// The row's second line, translated: what's happening now, else when it runs.
    private func summary(_ routine: Routine) -> String {
        if let active = runs.first(where: { $0.routineId == routine.id && $0.isActive }) { return L10n.tr(runLabel(active)) }
        if let waiting = routine.waitingLine({ L10n.tr($0) }) { return waiting }
        if routine.lastError != nil { return L10n.tr("Schedule needs attention") }
        if let last = runs.first(where: { $0.routineId == routine.id }), ["failed", "interrupted"].contains(last.status) {
            return L10n.tr("Last run {status}").replacingOccurrences(of: "{status}", with: L10n.tr(runLabel(last)).lowercased())
        }
        return routine.scheduleLine
    }

    private func runLabel(_ run: RoutineRun) -> String {
        switch run.status {
        case "pending": run.notBefore.map(retrying) ?? "Queued"
        case "starting": "Starting"
        case "running": "Running"
        case "recovering": "Resuming after restart"
        case "failed": "Failed"
        case "interrupted": "Interrupted"
        default: run.status.capitalized
        }
    }

    /// A retry of a run that failed before acting, waiting until `at` (Unix ms).
    private func retrying(_ at: Int64) -> String {
        let date = Date(milliseconds: at)
        return date > .now ? "Retrying at \(date.formatted(date: .omitted, time: .shortened))" : "Retrying"
    }

    private func animate(_ change: () -> Void) { withAnimation(Motion.reduced(Motion.layout, reduceMotion), change) }
    private func open(_ id: String?) { animate { editing = EditorTarget(id: UUID().uuidString, routineId: id) } }

    private func action(_ method: String, _ routine: Routine, enabled: Bool? = nil) {
        perform { try await $0.routineAction(method, botId: botId, id: routine.id, enabled: enabled) }
    }

    private func cancel(_ followUp: FollowUp) {
        perform { try await $0.cancelFollowUp(botId: botId, id: followUp.id) }
    }

    /// One change at a time, then the list as the host now has it.
    private func perform(_ change: @escaping @MainActor (HostClient) async throws -> Void) {
        guard !busy, let client = model.client else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                try await change(client)
                error = nil
                await load()
            } catch { self.error = error.localizedDescription }
        }
    }

    private func load() async {
        guard let client = model.client else { return }
        do {
            let result = try await client.routines(botId: botId)
            routines = result.routines
            runs = result.runs
            followUps = result.followUps ?? []
            loaded = true
            loadError = nil
        } catch is CancellationError {} catch { self.loadError = error.localizedDescription }
    }
}

struct EditorTarget: Identifiable {
    /// One per opening; kept when a new routine is saved and the editor stays on it.
    let id: String
    let routineId: String?

    /// A routine's editor waits until the routine is listed: a chat link can name one before the
    /// first load (or the next poll), and an empty form would save defaults over it.
    func isReady(in routines: [Routine]) -> Bool {
        routineId == nil || routines.contains { $0.id == routineId }
    }
}

extension Routine {
    /// When it runs: each schedule line translated, joined.
    var scheduleLine: String { triggerDescriptions.map { L10n.tr($0) }.joined(separator: " · ") }
}
