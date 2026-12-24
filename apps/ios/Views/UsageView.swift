import CodyncKit
import CodyncUI
import SwiftUI

/// One computer's usage (the Usage sheet, from the Settings tab's Usage card): its name, what its agents have used, and behind a button
/// which agents show and in what order. A `List` for the system's reordering, in edit mode only while arranging,
/// which is what limits a drag to the handle.
struct UsageView: View {
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var arranging = false
    /// The order just dropped: on screen until the host answers, so the row doesn't jump back.
    @State private var sentOrder: [String]?

    var body: some View {
        let usage = model.usage
        let services = usage.services(in: sentOrder)
        let editing = arranging && !services.isEmpty
        List {
            Section {
                if editing {
                    ForEach(services) { service in
                        ChooserRow(service: service, hasNoReading: usage.hasNoReading(service))
                    }
                    .onMove { source, destination in
                        UsageOrder.moved(services.map(\.id), from: source, to: destination).map(send)
                    }
                } else if usage.providers.isEmpty {
                    Text(L10n.tr("No usage information yet."))
                        .font(.subheadline)
                        .foregroundStyle(Palette.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .listRowBackground(Color.clear)
                } else {
                    // One row, not one each: a row that was on screen before edit mode keeps its place in the
                    // list under the same id, and the system then gives it no handle.
                    VStack(alignment: .leading, spacing: Space.s24) {
                        ForEach(usage.providers) { ProviderLimits(provider: $0) }
                    }
                    .listRowInsets(EdgeInsets(top: Space.s14, leading: Space.s16, bottom: Space.s14, trailing: Space.s16))
                }
            } header: {
                heading(canArrange: !services.isEmpty, editing: editing)
            } footer: {
                if editing {
                    Text(L10n.tr("On by default for the agents your bots run."))
                        .font(.caption)
                        .foregroundStyle(Palette.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .listRowBackground(Palette.surface)
            .listRowSeparator(.hidden)
            .environment(\.layoutDirection, .leftToRight)
        }
        .listStyle(.insetGrouped)
        // The system keeps its reorder handle at the row's trailing edge: this makes that the left.
        .environment(\.layoutDirection, .rightToLeft)
        .scrollContentBackground(.hidden)
        .scrollIndicators(.hidden)
        .environment(\.editMode, .constant(editing ? .active : .inactive))
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: usage.providers.map(\.id))
        .background(Palette.background)
        .refreshable { await model.refreshUsage() }
    }

    private func heading(canArrange: Bool, editing: Bool) -> some View {
        HStack(spacing: Space.s6) {
            ComputerBadge(model.computer, size: 20)
            Text(model.hostName)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Palette.text)
                .lineLimit(1)
            Spacer(minLength: 0)
            if canArrange {
                IconButton(editing ? "Done" : "Choose and arrange", systemImage: editing ? "checkmark" : "slider.horizontal.3") {
                    withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { arranging = !editing }
                }
                // Its glyph over the switches' edge.
                .padding(.trailing, -Space.s8)
            }
        }
        .textCase(nil)
    }

    /// Holds `ids` on screen until the answer lands, or until a refusal puts the host's order back.
    private func send(_ ids: [String]) {
        sentOrder = ids
        Task {
            await model.setUsageOrder(ids)
            // A later drop keeps its own order on screen until its own answer.
            if sentOrder == ids { sentOrder = nil }
        }
    }
}

/// An agent's name, its switch, and the system's handle beside it.
private struct ChooserRow: View {
    let service: UsageService
    let hasNoReading: Bool
    @Environment(BotStore.self) private var model

    var body: some View {
        Toggle(isOn: Binding(get: { service.shown }, set: { shown in
            Task { await model.setUsageShown(service.id, shown: shown) }
        })) {
            HStack(spacing: Space.s8) {
                Mascot(provider: service.provider)
                WrapLayout(spacing: Space.s8, lineSpacing: 0, fill: .greedy) {
                    Text(service.name).foregroundStyle(Palette.text).lineLimit(1)
                    if hasNoReading { Text(L10n.tr("No reading yet")).foregroundStyle(Palette.secondary) }
                }
                .font(.subheadline)
            }
        }
        .toggleStyle(.codync)
    }
}

/// An agent's mascot or logo, whichever the widgets' setting chose.
private struct Mascot: View {
    let provider: UsageProvider
    @AppStorage(SharedStore.usageIconStyleKey, store: UserDefaults(suiteName: SharedStore.appGroup))
    private var usageIconStyle = UsageIconStyle.character.rawValue

    var body: some View {
        ProviderMascot(provider, size: 20, style: UsageIconStyle(rawValue: usageIconStyle) ?? .character)
    }
}

/// The Settings tab's Usage card: each shown agent's tightest limit (the weekly one, most often) as a bar, so how much
/// is left shows without opening anything; a tap opens the whole Usage sheet.
struct UsageSummary: View {
    @Environment(BotStore.self) private var model

    var body: some View {
        let providers = model.usage.providers
        VStack(alignment: .leading, spacing: Space.s16) {
            RowLabel("Usage limits", systemImage: "chart.bar.fill", chevron: true)
            if providers.allSatisfy({ $0.tightest == nil }) {
                Text(L10n.tr("No usage information yet."))
                    .font(.subheadline)
                    .foregroundStyle(Palette.secondary)
            }
            ForEach(providers) { provider in
                if let window = provider.tightest {
                    VStack(alignment: .leading, spacing: Space.s8) {
                        HStack(spacing: Space.s8) {
                            Mascot(provider: provider)
                            Text(provider.name).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
                        }
                        WindowLimit(window: window, tint: provider.widgetTint)
                    }
                }
            }
        }
        .contentShape(Rectangle())
    }
}

private struct ProviderLimits: View {
    let provider: UsageProvider

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s12) {
            HStack(spacing: Space.s8) {
                Mascot(provider: provider)
                Text(provider.name).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
            }
            ForEach(provider.logins) { login in
                if !provider.loginProfiles.isEmpty {
                    quiet(login.name ?? L10n.tr("Default login profile"))
                    if login.windows.isEmpty { quiet(L10n.tr("No reading yet")) }
                }
                windows(login.windows)
                if login.isOutOfDate { quiet(L10n.tr("Out of date")) }
            }
        }
    }

    private func windows(_ windows: [UsageWindow]) -> some View {
        ForEach(windows) { WindowLimit(window: $0, tint: provider.widgetTint) }
    }

    private func quiet(_ text: String) -> some View {
        Text(text).font(.subheadline).foregroundStyle(Palette.secondary)
    }
}

/// A limit's name and when it resets, how much is used, and under them the bar; or the note an agent gives instead.
private struct WindowLimit: View {
    let window: UsageWindow
    let tint: Color

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s6) {
            WordsRow(spacing: Space.s8) {
                WrapLayout(spacing: Space.s8, lineSpacing: 0, fill: .greedy) {
                    Text(L10n.tr(window.title)).foregroundStyle(Palette.text)
                    if window.text == nil, let reset = window.resetsShort() { Text(L10n.resetLine(reset)).foregroundStyle(Palette.secondary) }
                }
            } beside: {
                if let note = window.text {
                    Text(L10n.tr(note)).foregroundStyle(Palette.secondary)
                } else {
                    Text("\(Int(window.percent.rounded()))%")
                        .fontWeight(.medium)
                        .monospacedDigit()
                        .foregroundStyle(Palette.text)
                        .accessibilityLabel(window.usedText)
                }
            }
            .font(.subheadline)
            // One stop for VoiceOver, which the bar has nothing to add to: "Session, resets 2h 24m, 38% used".
            .accessibilityElement(children: .combine)
            if window.text == nil {
                UsageTicks(percent: window.percent, tint: tint, height: 5)
                    .accessibilityHidden(true)
            }
        }
    }
}
