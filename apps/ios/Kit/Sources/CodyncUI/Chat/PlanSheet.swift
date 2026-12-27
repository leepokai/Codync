import CodyncKit
import SwiftUI

/// Which plan a sheet shows: a plan thread's task, at `version` (a `Plan saved` row's), else its latest.
struct PlanTarget: Identifiable {
    let taskId: String
    var version: Int?

    var id: String { "\(taskId)/\(version.map(String.init) ?? "latest")" }
}

/// A plan thread's plan (`readPlan`), from its header's `doc.text` button or a `Plan saved` row: the version asked for,
/// else the latest, as rendered Markdown, under a bar with its title and the version menu (every saved version, newest
/// first). A spinner while it loads, "No plan saved yet" before the first save, an error line when it can't be read.
struct PlanSheet: View {
    let botId: String
    let target: PlanTarget
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The version picked in the menu; nil for the one `target` names.
    @State private var picked: Int?
    @State private var state = LoadState.loading
    /// Bumped by Try again, to read the plan once more.
    @State private var attempt = 0

    enum LoadState {
        case loading, loaded(PlanText), noPlan, failed(String)
    }

    private var asked: Int? { picked ?? target.version }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader {
                Text(verbatim: title)
            } trailing: {
                if case let .loaded(plan) = state, plan.versions.count > 1 { versionMenu(plan) }
            }
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .transition(.opacity)
        }
        .background(Palette.background)
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: stateKey)
        .task(id: [asked, attempt]) { await load(asked) }
    }

    private var title: String {
        if case let .loaded(plan) = state, !plan.doc.title.isEmpty { return plan.doc.title }
        return L10n.tr("Plan")
    }

    /// What tells the states apart, for the fade between them.
    private var stateKey: String {
        switch state {
        case .loading: "loading"
        case let .loaded(plan): "v\(plan.doc.version)"
        case .noPlan: "none"
        case .failed: "failed"
        }
    }

    @ViewBuilder private var content: some View {
        switch state {
        case .loading:
            Spinner(size: 14)
                .accessibilityLabel(L10n.tr("Loading"))
                .padding(.top, Space.s40)
        case let .loaded(plan):
            ScrollView {
                MarkdownText(plan.text)
                    .equatable()
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, Space.s20)
                    .padding(.vertical, Space.s16)
            }
            .accessibilityIdentifier("plan-text")
        case .noPlan:
            Text(L10n.tr("No plan saved yet"))
                .font(.footnote)
                .foregroundStyle(Palette.tertiary)
                .padding(.top, Space.s40)
        case let .failed(error):
            VStack(spacing: Space.s8) {
                Text(L10n.tr(error))
                    .font(.footnote)
                    .foregroundStyle(Palette.danger)
                    .multilineTextAlignment(.center)
                    .textSelection(.enabled)
                Button(L10n.tr("Try again")) {
                    state = .loading
                    attempt += 1
                }
                .buttonStyle(.secondary)
            }
            .padding(.horizontal, Space.s20)
            .padding(.top, Space.s40)
        }
    }

    /// Every saved version, newest first, the shown one checked.
    private func versionMenu(_ plan: PlanText) -> some View {
        DropdownMenu {
            plan.versions.map { version in
                let name = version.title.isEmpty ? version.label : "\(version.label) · \(version.title)"
                return MenuItem(name, selected: version.version == plan.doc.version, verbatim: true) { picked = version.version }
            }
        } label: {
            HStack(spacing: Space.s4) {
                Text(verbatim: plan.doc.label)
                Image(systemName: "chevron.down").font(.caption2.weight(.semibold))
            }
        }
        .accessibilityLabel(L10n.tr("Versions"))
        .accessibilityValue(plan.doc.label)
        .accessibilityIdentifier("plan-versions")
    }

    private func load(_ version: Int?) async {
        // Another version keeps the one shown until it comes.
        if case .loaded = state {} else { state = .loading }
        do {
            let plan = try await model.readPlan(botId, taskId: target.taskId, version: version)
            state = .loaded(plan)
            Analytics.shared.capture(.planViewed(version: plan.doc.version))
        } catch is CancellationError {
        } catch {
            state = PlanText.isNoPlanYet(error) ? .noPlan : .failed(error.localizedDescription)
        }
    }
}
