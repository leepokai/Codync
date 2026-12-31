import CodyncKit
import SwiftUI

/// One run: each step's status and output, and an approval step answered in place. A step run on its own (outside
/// any run, opened from its push) shows alone, its approval answered the same way.
struct WorkflowRunView: View {
    enum Target: Hashable {
        case run(String)
        case step(String)
    }

    let target: Target

    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var run: WorkflowRunDetail?
    @State private var soloStep: WorkflowStep?
    @State private var expanded: Set<String> = []
    @State private var unfolded: Set<String> = []
    @State private var expandedInput: Set<String> = []
    @State private var error: String?
    @State private var busy = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.s16) {
                if let run {
                    overview(run)
                    if run.source == "claude" {
                        Text(L10n.tr("Read only")).font(.caption).foregroundStyle(Palette.secondary)
                    } else if ["running", "approval"].contains(run.status) {
                        Button(L10n.tr("Stop")) { Task { await control(run) } }
                            .buttonStyle(.secondary)
                            .disabled(busy || model.isOffline)
                    }
                    if let error {
                        Text(L10n.tr(error)).font(.caption).foregroundStyle(Palette.danger).textSelection(.enabled)
                    }
                    let steps = orderedSteps(run).filter { $0.foldedUnder.map(unfolded.contains) ?? true }
                    ForEach(Array(steps.enumerated()), id: \.element.id) { index, step in
                        if let phase = step.phase, !phase.isEmpty, index == 0 || steps[index - 1].phase != phase {
                            Text(phase).font(.headline).foregroundStyle(Palette.text)
                        }
                        stepCard(step)
                        if let counts = step.moreStates {
                            let label = counts.keys.sorted().map { key in
                                "\(counts[key, default: 0]) " + L10n.tr(WorkflowCopy.status(key) ?? key)
                            }.joined(separator: " · ")
                            let open = unfolded.contains(step.id)
                            disclosure(L10n.tr(open ? "Show less" : "Show more") + " · " + label, open: open) {
                                if open { unfolded.remove(step.id) } else { unfolded.insert(step.id) }
                            }
                        }
                    }
                } else if let soloStep {
                    if let error {
                        Text(L10n.tr(error)).font(.caption).foregroundStyle(Palette.danger).textSelection(.enabled)
                    }
                    stepCard(soloStep)
                } else if let error {
                    Text(L10n.tr(error)).font(.callout).foregroundStyle(Palette.danger)
                } else {
                    Spinner()
                }
            }
            .padding(Space.s20)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Palette.background)
        .navigationTitle(run.map { $0.source == "claude" ? "Claude Code" : WorkflowCopy.runTitle($0.number) } ?? soloStep.map(shownTitle) ?? "")
        .navigationBarTitleDisplayMode(.large)
        .toolbar(.hidden, for: .tabBar)
        .task(id: model.workflowRunReload) { await reload() }
        .tracked(.screenViewed(target.screen))
    }

    private func subtitle(_ run: WorkflowRunDetail) -> String {
        if run.summary.isOpen { return L10n.tr(WorkflowCopy.status(run.status) ?? "Running") }
        guard let ended = run.endedAt, let status = WorkflowCopy.status(run.status) else {
            return L10n.tr(WorkflowCopy.status(run.status) ?? run.status)
        }
        let time = AppFormat.dateTime(Date(milliseconds: ended))
        let duration = WorkflowCopy.duration(from: run.startedAt, to: ended)
        return L10n.tr("\(status) · \(time) · \(duration)")
    }

    private func orderedSteps(_ run: WorkflowRunDetail) -> [WorkflowStep] {
        if run.graph.nodes.isEmpty || run.steps.contains(where: { $0.phase?.isEmpty == false }) { return run.steps }
        let order = WorkflowLayout.readingOrder(of: run.graph)
        let ranked = Dictionary(uniqueKeysWithValues: order.enumerated().map { ($0.element, $0.offset) })
        return run.steps.sorted {
            let left = ranked[$0.nodeId] ?? 0
            let right = ranked[$1.nodeId] ?? 0
            if left != right { return left < right }
            return $0.attempt < $1.attempt
        }
    }

    private func overview(_ run: WorkflowRunDetail) -> some View {
        VStack(alignment: .leading, spacing: Space.s12) {
            HStack(alignment: .center, spacing: Space.s10) {
                Text(subtitle(run))
                    .font(.subheadline)
                    .foregroundStyle(Palette.secondary)
                Spacer(minLength: Space.s8)
                RunMark(status: run.status)
            }
            if let fraction = progressFraction(run) {
                RunProgress(fraction: fraction, status: run.status)
            }
        }
        .padding(Space.s14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.surface, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
    }

    private func stepCard(_ step: WorkflowStep) -> some View {
        let open = expanded.contains(step.id)
        let inputOpen = expandedInput.contains(step.id)
        let live = step.status == "running" || step.status == "stopping"
        return VStack(alignment: .leading, spacing: Space.s10) {
            HStack(alignment: .center, spacing: Space.s10) {
                Image(systemName: kindSymbol(step.kind))
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(Palette.text)
                    .frame(width: 32, height: 32)
                    .background(Palette.background, in: RoundedRectangle(cornerRadius: Radius.tile(32), style: .continuous))
                WordsRow {
                    Text(shownTitle(step))
                        .font(.body.weight(.medium))
                        .foregroundStyle(Palette.text)
                        .lineLimit(2)
                } beside: {
                    RunStatusPill(status: step.status)
                }
            }
            if let start = step.startedAt, let end = step.endedAt {
                Text(WorkflowCopy.duration(from: start, to: end)).font(.caption).foregroundStyle(Palette.secondary)
            }
            if let agents = step.agents, !agents.isEmpty {
                Text(agents.joined(separator: " → ")).font(.caption).foregroundStyle(Palette.secondary)
            }
            if step.status == "approval" {
                WrapLayout(spacing: Space.s10, lineSpacing: Space.s8, fill: .greedy) {
                    Button(L10n.tr("Approve")) { Task { await decide(step, approved: true) } }
                        .buttonStyle(.primary)
                    Button(L10n.tr("Reject")) { Task { await decide(step, approved: false) } }
                        .buttonStyle(.secondary)
                }
                .disabled(busy || model.isOffline)
            }
            if let run, run.source != "claude", ["failed", "stopped"].contains(run.status),
               step.status == "failed", !step.nodeId.contains("#"),
               run.steps.last(where: { $0.nodeId == step.nodeId })?.id == step.id {
                Button(L10n.tr("Retry")) { Task { await control(run, retry: step.id) } }
                    .buttonStyle(.primary)
                    .disabled(busy || model.isOffline)
            }
            if step.status == "failed", let message = step.error, !message.isEmpty {
                Text(L10n.tr(message)).font(.caption).foregroundStyle(Palette.danger)
            }
            if step.supportsActivity == true {
                StepActivity(step: step.id, status: step.status).id(step.id)
            }
            if !step.input.isEmpty {
                disclosure(L10n.tr(inputOpen ? "Hide input" : "Show input"), open: inputOpen) {
                    withAnimation(Motion.reduced(Motion.layout, reduceMotion)) {
                        if inputOpen { expandedInput.remove(step.id) } else { expandedInput.insert(step.id) }
                    }
                }
                if inputOpen { quote(step.input) }
            }
            if let output = step.output, !output.isEmpty {
                disclosure(outputLabel(step, open: open), open: open) {
                    withAnimation(Motion.reduced(Motion.layout, reduceMotion)) {
                        if open { expanded.remove(step.id) } else { expanded.insert(step.id) }
                    }
                }
                if open { quote(output) }
            }
        }
        .padding(Space.s14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(live ? Palette.bubbleUser : Palette.surface, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
    }

    private func disclosure(_ title: String, open: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: Space.s8) {
                Text(title)
                    .font(.callout)
                    .foregroundStyle(Palette.secondary)
                    .lineLimit(2)
                Spacer(minLength: Space.s8)
                Image(systemName: "chevron.right")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Palette.tertiary)
                    .rotationEffect(.degrees(open ? 90 : 0))
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private func quote(_ text: String) -> some View {
        Text(text)
            .font(.callout)
            .foregroundStyle(Palette.text)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(Space.s12)
            .background(Palette.background, in: RoundedRectangle(cornerRadius: Radius.m, style: .continuous))
    }

    private func outputLabel(_ step: WorkflowStep, open: Bool) -> String {
        let verb = L10n.tr(open ? "Hide output" : "Show output")
        guard !open, let started = step.startedAt, let ended = step.endedAt else { return verb }
        let time = AppFormat.dateTime(Date(milliseconds: ended))
        return "\(verb) · \(time) · \(WorkflowCopy.duration(from: started, to: ended))"
    }

    private func shownTitle(_ step: WorkflowStep) -> String {
        switch step.title {
        case "Agent", "Notification", "Prompt", "Condition", "Approval", "Chat", "Manual", "Schedule", "Webhook", "Note":
            L10n.tr(step.title)
        default:
            step.title
        }
    }

    private func kindSymbol(_ kind: String) -> String {
        switch kind {
        case "trigger": "bolt.fill"
        case "prompt": "text.alignleft"
        case "agent": "person.fill"
        case "condition": "arrow.triangle.branch"
        case "approval": "checkmark.seal"
        case "output": "bell.fill"
        default: "note.text"
        }
    }

    private func progressFraction(_ run: WorkflowRunDetail) -> Double? {
        let steps = orderedSteps(run)
        guard !steps.isEmpty else { return nil }
        let done = steps.filter { ["done", "failed", "stopped", "skipped"].contains($0.status) }.count
        return Double(done) / Double(steps.count)
    }

    private func reload() async {
        guard let client = model.client else { return }
        switch target {
        case let .run(runId): await reloadRun(runId, client)
        case let .step(stepId): await reloadStep(stepId, client)
        }
    }

    private func reloadStep(_ stepId: String, _ client: HostClient) async {
        do {
            soloStep = try await client.workflowStep(stepId)
            error = nil
        } catch {
            if soloStep == nil { self.error = error.localizedDescription }
        }
    }

    private func reloadRun(_ runId: String, _ client: HostClient) async {
        do {
            let loaded = try await client.workflowRun(runId)
            run = loaded
            if expanded.isEmpty {
                expanded = Set(loaded.steps.compactMap { step in
                    guard let output = step.output, !output.isEmpty else { return nil }
                    return step.id
                })
            }
            error = nil
        } catch {
            if run == nil { self.error = error.localizedDescription }
        }
    }

    private func control(_ run: WorkflowRunDetail, retry: String? = nil) async {
        guard !busy, let client = model.client else { return }
        busy = true
        defer { busy = false }
        do {
            if let retry { try await client.retryWorkflowStep(retry) }
            else { try await client.stopWorkflowRun(run.id) }
            await reload()
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func decide(_ step: WorkflowStep, approved: Bool) async {
        guard let client = model.client else { return }
        busy = true
        defer { busy = false }
        do {
            try await client.decideWorkflowStep(step.id, approved: approved)
            await reload()
        } catch {
            self.error = error.localizedDescription
        }
    }
}

private extension WorkflowRunView.Target {
    var screen: AnalyticsEvent.Screen {
        switch self {
        case .run: .workflowRun
        case .step: .workflowStep
        }
    }
}

/// A colored mark for the run. Ink comes from the palette, so light and dark stay readable.
private struct RunMark: View {
    let status: String

    var body: some View {
        Group {
            if let symbol {
                Image(systemName: symbol)
                    .font(.body.weight(.semibold))
                    .foregroundStyle(RunTone.ink(status))
            } else {
                // A run that is going: the working orb, as on every working row.
                ThinkingOrb(size: 17, color: RunTone.ink(status))
            }
        }
        .accessibilityElement()
        .accessibilityLabel(L10n.tr(WorkflowCopy.status(status) ?? status))
    }

    private var symbol: String? {
        switch status {
        case "done": "checkmark.circle.fill"
        case "failed": "xmark.circle.fill"
        case "approval": "exclamationmark.circle.fill"
        case "running", "stopping": nil
        default: "circle"
        }
    }
}

/// Status word on a faint wash of the same ink.
private struct RunStatusPill: View {
    let status: String

    var body: some View {
        let ink = RunTone.ink(status)
        HStack(spacing: Space.s4) {
            if let mark = RunTone.mark(status) {
                Image(systemName: mark).font(.caption2.weight(.bold))
            }
            Text(L10n.tr(WorkflowCopy.status(status) ?? status))
                .font(.caption.weight(.medium))
        }
        .foregroundStyle(ink)
        .padding(.horizontal, Space.s8)
        .padding(.vertical, Space.s4)
        .background(ink.opacity(0.14), in: Capsule())
    }
}

/// How far the run has got. The track is the dim ink; the fill is the status color.
private struct RunProgress: View {
    var fraction: Double
    var status: String

    var body: some View {
        GeometryReader { geo in
            Capsule().fill(Palette.accentDim)
            Capsule()
                .fill(RunTone.ink(status))
                .frame(width: max(0, geo.size.width * fraction))
        }
        .frame(height: 4)
        .accessibilityLabel(L10n.tr(WorkflowCopy.status(status) ?? status))
    }
}

private enum RunTone {
    static func ink(_ status: String) -> Color {
        switch status {
        case "done": Palette.added
        case "failed": Palette.danger
        case "approval": Palette.attention
        case "running", "stopping": Palette.accent
        default: Palette.secondary
        }
    }

    static func mark(_ status: String) -> String? {
        switch status {
        case "done": "checkmark.circle.fill"
        case "failed": "xmark.circle.fill"
        case "approval": "exclamationmark.circle.fill"
        default: nil
        }
    }
}

/// Recent runs, 20 at a time. The next page asks for 20 more.
struct WorkflowRunsList: View {
    let workflowId: String
    let title: String

    @Environment(BotStore.self) private var model
    @State private var runs: [WorkflowRunSummary] = []
    @State private var hasMore = false
    @State private var opened: WorkflowRunRoute?
    @State private var error: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.s4) {
                if let error {
                    Text(L10n.tr(error)).font(.caption).foregroundStyle(Palette.danger)
                }
                ForEach(runs) { run in
                    Button { opened = WorkflowRunRoute(.run(run.id)) } label: {
                        VStack(alignment: .leading, spacing: Space.s2) {
                            Text(WorkflowCopy.runTitle(run.number)).foregroundStyle(Palette.text)
                            HStack(spacing: Space.s6) {
                                if let status = WorkflowCopy.status(run.status) {
                                    Text(L10n.tr(status))
                                }
                                Text(AppFormat.dateTime(Date(milliseconds: run.startedAt)))
                                if let ended = run.endedAt {
                                    Text(WorkflowCopy.duration(from: run.startedAt, to: ended))
                                }
                            }
                            .font(.caption)
                            .foregroundStyle(Palette.secondary)
                        }
                        .padding(.vertical, Space.s10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                if hasMore {
                    Button(L10n.tr("Show older runs")) {
                        guard let last = runs.last else { return }
                        Task { await reload(before: (startedAt: last.startedAt, id: last.id)) }
                    }
                    .buttonStyle(.secondary)
                    .padding(.top, Space.s8)
                }
            }
            .padding(Space.s20)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Palette.background)
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .navigationDestination(item: $opened) { route in
            WorkflowRunView(target: route.target)
                .environment(model)
        }
        .task { await reload(before: nil) }
        .onChange(of: model.workflowRunReload) { _, _ in Task { await reload(before: nil) } }
    }

    private func reload(before cursor: (startedAt: Int64, id: String)?) async {
        guard let client = model.client else { return }
        do {
            let page = try await client.workflowRuns(workflowId, limit: 20, before: cursor)
            if let cursor {
                let seen = Set(runs.map(\.id))
                runs.append(contentsOf: page.runs.filter { !seen.contains($0.id) && $0.id != cursor.id })
            } else {
                runs = page.runs
            }
            hasMore = page.hasMore
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

private struct StepActivity: View {
    let step: String
    let status: String
    @Environment(BotStore.self) private var model
    @State private var open = false
    @State private var text = ""
    @State private var before: Int64?
    @State private var cursor: Int64?
    @State private var error: String?

    var body: some View {
        DisclosureGroup(L10n.tr("Activity"), isExpanded: $open) {
            if open {
                VStack(alignment: .leading, spacing: Space.s8) {
                    if let before { Button(L10n.tr("Load earlier messages")) { cursor = before } }
                    if let error { Text(L10n.tr(error)).foregroundStyle(Palette.danger) }
                    Text(text).textSelection(.enabled)
                }
                .font(.callout)
                .task(id: "\(status)-\(cursor ?? 0)") {
                    guard let client = model.client else { return }
                    do {
                        repeat {
                            let page = try await client.workflowLog(step, before: cursor)
                            try Task.checkCancellation()
                            text = page.0.isEmpty ? L10n.tr("No messages yet.") : page.0
                            before = page.1
                            error = nil
                            guard cursor == nil, status == "running" else { return }
                            try await Task.sleep(for: .seconds(3))
                        } while !Task.isCancelled
                    } catch is CancellationError {
                        return
                    } catch {
                        if !Task.isCancelled { self.error = error.localizedDescription }
                    }
                }
            }
        }
        .onChange(of: open) { _, value in if !value { cursor = nil } }
    }
}
