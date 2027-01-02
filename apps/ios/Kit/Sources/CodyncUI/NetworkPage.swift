import CodyncKit
import SwiftUI

extension Image {
    /// The codync-network mark (host/crates/network/assets/icon.png); SF Symbols has none.
    public static var codyncNetwork: Image { Image("codync-network", bundle: .module) }
}

/// A computer's networks of the user's other computers, read-only: who is in each, whether each one
/// answers and which bots it offers, who may message this computer's bots there, and whether cloud
/// assistants may reach them. The one setting here is the computer's limit on its sessions' wakes.
/// Changes are made at a computer. The computer is the `BotStore` in the environment.
public struct NetworkPage: View {
    /// Opened as a sheet, where the page brings its own header.
    let inSheet: Bool
    @Environment(BotStore.self) private var store
    @State private var showOlder = false

    public init(inSheet: Bool = false) { self.inSheet = inSheet }

    public var body: some View {
        VStack(spacing: 0) {
            if inSheet {
                ModalHeader {
                    HStack(spacing: Space.s8) {
                        Image.codyncNetwork.resizable().scaledToFit().frame(width: 26, height: 26).accessibilityHidden(true)
                        Text(L10n.tr("Network"))
                    }
                }
            }
            CardForm {
                if store.network?.hasContent != true {
                    EmptyState(title: "No network yet", image: .codyncNetwork.resizable(),
                               message: "Add this computer to a network to let its bots work on other computers.")
                }
                let networks = store.network?.networks ?? []
                ForEach(networks) { network in
                    // One section per network: its computers, then who may message the bots here.
                    CardSection(network.name) {
                        ForEach(network.computers ?? []) { NetworkComputerRow(computer: $0) }
                    }
                    let fallback = store.network?.accessRules?.networkDefault(network.id)
                    if network.rules?.isEmpty == false || fallback != nil {
                        CardSection("Who may message bots here", footer: network.rulesFooter(listed: fallback != nil)) {
                            ForEach(Array((network.rules ?? []).enumerated()), id: \.offset) { _, rule in
                                VStack(alignment: .leading, spacing: Space.s2) {
                                    Text(network.text(of: rule)).font(.subheadline).foregroundStyle(Palette.text)
                                    if let note = rule.note { Text(note).font(.caption).foregroundStyle(Palette.secondary) }
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.vertical, Space.s4)
                                .accessibilityElement(children: .combine)
                            }
                            if let fallback {
                                AccessRuleRow(
                                    text: "\(L10n.tr("Any computer")) → \(L10n.tr("any bot"))", level: fallback.level.title, note: fallback.note)
                            }
                        }
                    }
                }
                // The note that changes happen at a computer closes the networks, after the last one's rules.
                if !networks.isEmpty {
                    CardSection(footer: "Changes are made on a computer: in Codync's settings there, or with codync-host network.") {}
                }
                if let sessions = store.network?.sessions, !sessions.isEmpty {
                    // In the host's order: running first, then the most recent.
                    let older = sessions.filter { $0.older == true }
                    CardSection("Agents", footer: "Bots and other agents message these sessions at their address; each reads its mail itself.") {
                        ForEach(sessions.filter { $0.older != true }) { NetworkSessionRow(session: $0) }
                        if !older.isEmpty {
                            Disclosure(isExpanded: $showOlder) {
                                ForEach(older) { NetworkSessionRow(session: $0) }
                            } label: {
                                Text(L10n.fill(L10n.tr("Older sessions: {count}"), ["count": "\(older.count)"]))
                                    .font(.subheadline).foregroundStyle(Palette.secondary)
                            }
                            .accessibilityIdentifier("network.olderSessions")
                        }
                    }
                }
                if let wakes = store.network?.sessionWakes {
                    // The computer's, not a bot's: these sessions belong to no bot.
                    CardSection("Limits") {
                        LimitControl(
                            title: "Limit session wake-ups",
                            detail: "A coding agent session on this computer is woken by new letters at most this many times an hour. Off: every letter can wake it.",
                            label: "Per hour", unit: .count, id: "limit-sessionWakes",
                            range: Limit.sessionWakesRange, step: Limit.sessionWakesStep,
                            limit: Binding(get: { wakes }, set: { limit in Task { await store.setSessionWakes(limit) } }))
                    }
                }
                if let assistants = store.network?.cloudAssistants, !assistants.isEmpty {
                    CloudAssistantsCard(assistants: assistants)
                }
                if store.network?.assistantsAvailable == true {
                    CardSection(footer: "ChatGPT or Claude in your Codync account can message this computer's bots when it's on. Codync's cloud can read these calls.") {
                        ValueRow("Cloud assistants", value: store.network?.assistants == true ? "On" : "Off")
                    }
                }
                // The access table's cloud, session and app rows, the defaults last, then this computer's own; each
                // network's computers are in its rules card above.
                if let rules = store.network?.accessRules, !rules.listedRows.isEmpty || rules.local != nil {
                    CardSection("Who may do what here", footer: "Change these on the computer.") {
                        ForEach(Array(rules.listedRows.enumerated()), id: \.offset) { _, row in
                            AccessRuleRow(text: row.text, level: row.levelTitle, note: row.defaultNote, marksApp: row.goesToApp && row.defaultLevel == nil)
                        }
                        if let local = rules.local {
                            AccessRuleRow(
                                text: L10n.tr("Between your threads and bots"), level: local.level.title, note: local.note,
                                detail: local.detail.map { L10n.tr($0) })
                        }
                    }
                }
            }
            .animation(Motion.layout, value: store.network)
        }
        .background(Palette.background)
        // Presence as of now: the host asks the others when stale, and its event updates this.
        .task { await store.refreshNetwork() }
        .tracked(.screenViewed(.network))
    }
}

/// One access rule, read-only: whom it is about and its level (`level`, untranslated). A default says so under its name;
/// a rule to an app says that too, beside a bot of the same name.
private struct AccessRuleRow: View {
    let text: String
    let level: String
    var note: String?
    var detail: String?
    var marksApp = false

    var body: some View {
        WordsRow {
            rule.foregroundStyle(Palette.text)
            if let note { Text(note).font(.caption).foregroundStyle(Palette.secondary) }
            if let detail { Text(detail).font(.caption).foregroundStyle(Palette.tertiary) }
        } beside: {
            Text(L10n.tr(level)).foregroundStyle(Palette.secondary)
        }
        .accessibilityElement(children: .combine)
    }

    private var rule: Text {
        guard marksApp else { return Text(text) }
        let mark = Text(L10n.tr("App")).font(.caption).foregroundStyle(Palette.tertiary)
        return Text("\(Text(text)) \(mark)")
    }
}

/// A coding agent's session: whether it runs, its logo and title (else address), then its address, what it does and how it gets its mail.
private struct NetworkSessionRow: View {
    let session: NetworkView.Session

    var body: some View {
        HStack(spacing: Space.s8) {
            // No state, no dot: unknown isn't offline.
            Circle()
                .fill(session.runs == true ? Palette.added : Palette.tertiary)
                .frame(width: 7, height: 7)
                .opacity(session.state == nil ? 0 : 1)
                .accessibilityLabel(session.dotTitle.map { L10n.tr($0) } ?? "")
                .accessibilityHidden(session.dotTitle == nil)
            AgentIcon(registry: session.registry, size: 18)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(session.title ?? session.address).font(.body).foregroundStyle(Palette.text).lineLimit(1)
                if !detail.isEmpty {
                    Text(detail).font(.footnote).foregroundStyle(Palette.secondary).lineLimit(1)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, Space.s2)
        .accessibilityElement(children: .combine)
    }

    private var detail: String {
        [session.title == nil ? nil : session.address, session.stateTitle.map { L10n.tr($0) }, session.tierTitle.map { L10n.tr($0) }]
            .compactMap { $0 }.joined(separator: " · ")
    }
}

private struct NetworkComputerRow: View {
    let computer: NetworkView.Computer

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            WordsRow {
                Text(computer.name).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            } beside: {
                Text(L10n.tr(computer.role.title)).font(.footnote).foregroundStyle(Palette.secondary)
            }
            HStack(alignment: .firstTextBaseline, spacing: Space.s6) {
                Circle()
                    .fill(computer.online ? Palette.added : Palette.tertiary)
                    .frame(width: 7, height: 7)
                    .accessibilityHidden(true)
                Text(L10n.tr(presence))
                    .font(.footnote)
                    .foregroundStyle(Palette.secondary)
            }
            Text(bots)
                .font(.footnote)
                .foregroundStyle(Palette.tertiary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.vertical, Space.s2)
        .accessibilityElement(children: .combine)
    }

    private var presence: String {
        computer.me ? "This computer" : computer.online ? "Online" : "Away"
    }

    private var bots: String {
        let names = (computer.agents ?? []).map(\.name)
        return names.isEmpty ? L10n.tr("No bots") : names.joined(separator: ", ")
    }
}
