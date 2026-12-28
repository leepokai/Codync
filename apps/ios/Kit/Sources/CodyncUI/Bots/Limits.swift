import CodyncKit
import SwiftUI

/// A bot's Limits section: its usage brakes and its brakes on work without the user, each off by default, with the
/// level it acts at (docs/features/usage-limits.md#usage-brakes). Only the ones the host has (its bots say).
struct BotLimits: View {
    @Binding var draft: BotDraft
    let unlimitedThreads: Bool
    let mostThreads: Int

    private var nearUsage: [Limit.Key] { Limit.Key.nearUsage.filter { draft.limits?[$0.rawValue] != nil } }
    private var withoutYou: [Limit.Key] { Limit.Key.withoutYou.filter { draft.limits?[$0.rawValue] != nil } }

    var body: some View {
        if draft.maxThreads != nil || draft.slowNearLimit != nil || draft.pauseNearLimit != nil || draft.limits != nil
            || draft.agentMessaging != nil {
            CardSection("Limits", fold: "bot.limits") {
                // Only from a host with a box (its bots say).
                if let threads = draft.maxThreads {
                    ThreadsAtOnce(limit: Binding(get: { threads }, set: { draft.maxThreads = $0 }),
                                  unlimitedAllowed: unlimitedThreads, most: mostThreads)
                }
                LimitsHeading("Near usage limit")
                brake("brake-slow", "Slow down near usage limit",
                      detail: "Near the agent's usage limit, run one thread at a time. Off: up to Threads at once.",
                      on: \.slowNearLimit, percent: \.slowNearLimitPercent)
                brake("brake-pause", "Pause bot-to-bot work near usage limit",
                      detail: "Near an agent's usage limit, work bots hand each other without you pauses until you press Continue.",
                      on: \.pauseNearLimit, percent: \.pauseNearLimitPercent)
                ForEach(nearUsage, id: \.self) { LimitRows(key: $0, limits: $draft.limits) }
                if !withoutYou.isEmpty || draft.agentMessaging != nil {
                    LimitsHeading("Work without you")
                    ForEach(withoutYou, id: \.self) { LimitRows(key: $0, limits: $draft.limits) }
                }
                // Only for an agent with its own session messaging Codync can close (its bot says).
                if let allowed = draft.agentMessaging {
                    SwitchRow("Allow the agent's own session messaging",
                              detail: "The agent's own tools can message its other sessions on this computer, outside Codync, where you don't see them. Off: bots and threads talk only through Codync.",
                              isOn: Binding(get: { allowed }, set: { draft.agentMessaging = $0 }))
                        .accessibilityIdentifier("agent-messaging")
                }
            }
            .animation(Motion.layout, value: draft.maxThreads)
            .animation(Motion.layout, value: [draft.slowNearLimit, draft.pauseNearLimit])
            .animation(Motion.layout, value: draft.limits)
        }
    }

    /// One brake: its switch, and while it's on, the percent it starts at; `id` names that Starts at row, so a test
    /// reaches its stepper, not Threads at once's (Android's `brakeRow`).
    @ViewBuilder
    private func brake(_ id: String, _ title: String, detail: String, on: WritableKeyPath<BotDraft, Bool?>,
                       percent: WritableKeyPath<BotDraft, Int?>) -> some View {
        if let isOn = draft[keyPath: on] {
            SwitchRow(title, detail: detail, isOn: Binding(get: { isOn }, set: { draft[keyPath: on] = $0 }))
            if isOn, let at = draft[keyPath: percent] {
                ValueRow("Starts at") {
                    HStack(spacing: Space.s10) {
                        Text(verbatim: "\(at)%").monospacedDigit().foregroundStyle(Palette.text)
                        Stepper(L10n.tr("Starts at"), value: Binding(get: { at }, set: { draft[keyPath: percent] = $0 }),
                                in: Bot.brakePercents, step: Bot.brakeStep)
                            .labelsHidden()
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier(id)
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
    }
}

/// A group of limits inside the Limits card (as the group editor labels its Members).
struct LimitsHeading: View {
    let title: String

    init(_ title: String) { self.title = title }

    var body: some View {
        Text(L10n.tr(title))
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(Palette.secondary)
            .padding(.top, Space.s4)
    }
}

/// One limit of a `limits` map (a bot's or a group's): its switch, and while it's on, its number. Nothing when the
/// host doesn't have it.
struct LimitRows: View {
    let key: Limit.Key
    @Binding var limits: [String: Limit]?

    var body: some View {
        if let limit = limits?[key.rawValue] {
            LimitControl(title: key.title, detail: key.detail, label: key.label, unit: key.unit, id: "limit-\(key.rawValue)",
                         range: key.range, step: key.step,
                         limit: Binding(get: { limit }, set: { limits?[key.rawValue] = $0 }))
        }
    }
}

/// A limit's switch and, while on, the stepper for its number (`id` on that row for tests).
struct LimitControl: View {
    let title: String
    let detail: String
    let label: String
    let unit: Limit.Unit
    let id: String
    let range: ClosedRange<Int>
    let step: Int
    @Binding var limit: Limit

    var body: some View {
        SwitchRow(title, detail: detail, isOn: $limit.on)
        if limit.on {
            ValueRow(label) {
                HStack(spacing: Space.s10) {
                    Text(verbatim: shown).monospacedDigit().foregroundStyle(Palette.text)
                    Stepper(L10n.tr(label), value: $limit.at, in: range, step: step).labelsHidden()
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(id)
            .transition(.opacity.combined(with: .move(edge: .top)))
        }
    }

    private var shown: String {
        switch unit {
        case .percent: "\(limit.at)%"
        case .minutes: L10n.fill(L10n.tr("{count} min"), ["count": "\(limit.at)"])
        case .count: "\(limit.at)"
        }
    }
}

/// A bot's Threads at once: Unlimited or a Specific number typed in, which counts as soon as it is a whole number from
/// 1 to `most`. Anything else puts the last such number back when the field is left or submitted.
struct ThreadsAtOnce: View {
    @Binding var limit: ThreadLimit
    let unlimitedAllowed: Bool
    let most: Int
    @State private var text = ""
    @State private var selection: TextSelection?
    @FocusState private var typing: Bool

    private var count: Int? { if case .count(let n) = limit { n } else { nil } }

    var body: some View {
        if unlimitedAllowed {
            VStack(alignment: .leading, spacing: Space.s10) {
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(L10n.tr("Threads at once")).foregroundStyle(Palette.text)
                    Text(L10n.tr(count == nil ? "Every task starts as soon as it's handed over"
                                 : "At most this many run at once; the rest wait"))
                        .font(.caption).foregroundStyle(Palette.secondary)
                }
                // A tap on the choice it already has keeps the number typed.
                SegmentedChoice(selection: Binding(get: { count != nil }, set: { if $0 != (count != nil) { limit = $0 ? .count(Bot.defaultMaxThreads) : .unlimited } }),
                                options: [(false, "Unlimited"), (true, "Specific number")])
            }
        }
        if let count {
            ValueRow(unlimitedAllowed ? "At most" : "Threads at once") {
                TextField("", text: $text, selection: $selection)
                    .keyboardType(.numberPad).multilineTextAlignment(.trailing).monospacedDigit()
                    .frame(width: 56).fieldBox()
                    .focused($typing)
                    .onSubmit { apply(count) }
                    // A tap selects the whole number, so what's typed replaces it: the caret landed before the old
                    // digit and turned a typed 12 into 13 on an old 3.
                    .onChange(of: typing) { if typing { selectAll() } else { apply(count) } }
                    // The number pad has no Return and Save doesn't end the typing: a number that fits counts as typed.
                    .onChange(of: text) { if let typed { limit = .count(typed) } }
                    .accessibilityIdentifier("threads-at-once")
            }
            .onAppear { text = String(count) }
            .onChange(of: count) { if typed != count { text = String(count) } }
            .transition(.opacity.combined(with: .move(edge: .top)))
        }
    }

    /// The number in the field, when it is one the host takes.
    private var typed: Int? { Int(text.trimmingCharacters(in: .whitespaces)).flatMap { (1...most).contains($0) ? $0 : nil } }

    /// Selects the field's text once the tap that focused it has placed its caret.
    private func selectAll() {
        Task { @MainActor in
            await Task.yield()
            selection = TextSelection(range: text.startIndex..<text.endIndex)
        }
    }

    private func apply(_ old: Int) {
        let n = typed ?? old
        text = String(n)
        limit = .count(n)
    }
}
