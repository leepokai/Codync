import CodyncKit
import SwiftUI

/// A thread's composer with what the thread has open above it, side by side: its bot's browser, the pull request it is
/// tied to and its plan. Those that don't fit scroll sideways; with none open, only the composer, as it is alone.
struct ThreadPills<Composer: View>: View {
    let task: WorkTask
    /// The bot the browser belongs to.
    let name: String
    let pr: PullRequest?
    let openPlan: () -> Void
    @ViewBuilder let composer: Composer
    @Environment(BotStore.self) private var model
    @Environment(\.openURL) private var openURL
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var viewing = false

    var body: some View {
        let browser = task.thread.flatMap(model.openBrowser)
        let plan = task.isPlan ? task.planDoc : nil
        let none = browser == nil && pr == nil && plan == nil
        // One view that stays, for the sheet to outlive the browser it shows.
        VStack(spacing: Space.s8) {
            if !none {
                BoxPillRow {
                    if let browser { site(browser) }
                    if let pr { pull(pr) }
                    if let plan { document(plan) }
                }
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            composer
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: none)
        .codyncSheet(isPresented: $viewing) { BrowserView(id: task.thread ?? "", name: name) }
    }

    private func site(_ open: BrowserState.Open) -> some View {
        BoxPill { viewing = true } label: {
            Image(systemName: "globe").foregroundStyle(Palette.secondary)
            Text(open.label).foregroundStyle(open.needsYou ? Palette.attention : Palette.text)
        }
        .accessibilityLabel("\(L10n.tr("Browser")) · \(open.label)")
        .accessibilityIdentifier("browser-capsule")
    }

    private func pull(_ pr: PullRequest) -> some View {
        BoxPill { openURL.open(pr.url, as: .pullRequest) } label: {
            PullGlyph(pr: pr, size: 16)
            Text(verbatim: "#\(pr.number)").monospacedDigit()
        }
        .accessibilityLabel(pr.label { L10n.tr($0) })
        .accessibilityIdentifier("thread-pr")
    }

    private func document(_ plan: PlanVersion) -> some View {
        BoxPill(action: openPlan) {
            Image(systemName: "doc.text").foregroundStyle(Palette.secondary)
            Text(verbatim: "\(L10n.tr("Plan")) \(plan.label)").monospacedDigit()
        }
        .accessibilityIdentifier("thread-plan")
    }
}

/// A glass pill that stands over a message box: a mark and a word or two.
struct BoxPill<Label: View>: View {
    let action: () -> Void
    @ViewBuilder let label: Label

    var body: some View {
        Button(action: action) { BoxPillLabel { label } }
            .buttonStyle(PressScale())
            .glass(in: Capsule())
    }
}

/// What such a pill shows, for one that opens a menu: the glass goes around the menu.
struct BoxPillLabel<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        HStack(spacing: Space.s6) { content }
            .font(.subheadline)
            .foregroundStyle(Palette.text)
            .lineLimit(1)
            .frame(minHeight: 36)
            .padding(.horizontal, Space.s12)
            .contentShape(Capsule())
    }
}

/// Pills side by side over a message box; those that don't fit scroll sideways.
struct BoxPillRow<Pills: View>: View {
    @ViewBuilder let pills: Pills

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.s8) { pills }
                .padding(.horizontal, Space.s16)
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .scrollClipDisabled()
    }
}
