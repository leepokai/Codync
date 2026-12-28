import CodyncKit
import SwiftUI

/// One of the bot's other computers: its badge, name and state beside a switch that turns it on for the bot; once on,
/// what the bot may do there (Files, Shell, Use the computer, each with what it gives), the folders it works in and
/// what it runs there now. Every change goes to the host (`setBotComputer`), which asks that computer: what it asks
/// for more waits for Allow there ("Waiting for Allow on vps"), less applies at once.
struct BotComputerRow: View {
    let botId: String
    let row: BotComputer
    /// Shown before asking for more, when the bot lives on a cloud computer.
    let cloudWarning: String?
    /// Sends a change; the host's reason when it refused.
    let change: (BotComputerChange) async -> String?
    let stop: (RemoteJob) async -> String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var busy = false
    @State private var error: String?
    /// The folder prompt: to turn the computer on, or to add a folder.
    @State private var asking: FolderAsk?
    @State private var typed = ""
    /// A change that waits for the warning about a cloud computer's provider.
    @State private var warned: BotComputerChange?
    @State private var stopping: Set<String> = []

    private enum FolderAsk {
        case switchOn, add
    }

    private func phrase(_ text: String) -> String { L10n.fill(L10n.tr(text), ["computer": row.computer]) }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s10) {
            header
            if row.waitsForAllow {
                Label(phrase("Waiting for Allow on {computer}"), systemImage: "hourglass")
                    .font(.caption).foregroundStyle(Palette.secondary)
                    .transition(.opacity)
            }
            if row.isOn, let shown = row.shown {
                grants(shown)
                folders(shown)
                if !row.running.isEmpty { jobs }
            }
            if let error {
                Text(L10n.tr(error)).font(.caption).foregroundStyle(Palette.danger).textSelection(.enabled).transition(.opacity)
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: row)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: error)
        .textPrompt(asking == .add ? "Add folder" : phrase("Turn on {computer}"),
                    isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }),
                    message: [phrase("The full path of a folder on {computer} the bot may work in, such as /srv/app."), cloudWarning]
                        .compactMap(\.self).joined(separator: " "),
                    field: DialogField("/path/to/folder", text: $typed, keyboard: .URL)) {
            let path = RemoteFolder.fullPath(typed) ?? ""
            let ask = asking
            return [DialogAction(ask == .add ? "Add" : "Turn on", enabled: !path.isEmpty) {
                apply(ask == .add ? .adding(path, on: row, botId: botId) : .switchOn(row, botId: botId, folders: [path]))
            }]
        }
        .confirmation(phrase("Give a cloud computer access to {computer}?"),
                      isPresented: Binding(get: { warned != nil }, set: { if !$0 { warned = nil } }), message: cloudWarning) {
            guard let next = warned else { return [] }
            return [DialogAction("Allow") { apply(next) }]
        }
    }

    // MARK: header

    /// The computer's badge, which everything under the header starts beside.
    private static let badge: CGFloat = 20

    private var header: some View {
        // A closure, not `set: switchTo`: Xcode 26.6 crashes on the thunk it makes of the method.
        Toggle(isOn: Binding(get: { row.isOn }, set: { switchTo($0) })) {
            HStack(spacing: Space.s8) {
                ComputerBadge(os: row.os, size: Self.badge)
                WordsRow(spacing: Space.s8) {
                    Text(verbatim: row.computer)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                } beside: {
                    if busy { Spinner(size: 12) }
                    Text(status)
                        .font(.subheadline)
                        .foregroundStyle(row.status == .tooOld ? Palette.tertiary : Palette.secondary)
                }
            }
        }
        .toggleStyle(.codync)
        .disabled(!row.editable || busy)
        .accessibilityValue(status)
    }

    private var status: String {
        switch row.status {
        case .online: L10n.tr("Online")
        case let .away(since?): L10n.fill(L10n.tr("Away since {time}"), ["time": Self.time(since)])
        case .away(nil): L10n.tr("Away")
        case .tooOld: phrase("Codync on {computer} is too old for this")
        }
    }

    /// A time today, else its day too.
    private static func time(_ date: Date) -> String {
        Calendar.current.isDateInToday(date) ? AppFormat.time(date) : AppFormat.dateTime(date)
    }

    // MARK: grants

    private func grants(_ shown: RemoteGrant) -> some View {
        VStack(alignment: .leading, spacing: Space.s10) {
            grantSwitch(.files, "Files", detail: "Reads and changes files in its folders on {computer}.", shown)
            grantSwitch(.shell, "Shell", detail: "Runs commands on {computer} as its user.", shown)
            sandbox(shown)
            grantSwitch(.screen, "Use the computer",
                        detail: row.computerUse || shown.screen
                            ? "Sees and controls {computer}'s screen, signed-in apps included."
                            : "Set up Computer access on {computer} first.",
                        shown)
        }
        .padding(.leading, Self.badge + Space.s8)
        .transition(.opacity)
    }

    /// Under Shell: the Sandbox switch with what it keeps the commands to, or what turning it off gives up; or that the
    /// computer can't run one. Nothing from an older computer, which ignores the switch.
    @ViewBuilder private func sandbox(_ shown: RemoteGrant) -> some View {
        if row.hasSandboxSwitch {
            let on = shown.sandbox == .on
            SwitchRow("Sandbox", detail: phrase(on
                    ? "Its commands can change only its folders on {computer}; your credentials and Codync's data stay hidden."
                    : "Off: its commands reach everything {computer}'s user can, Codync's data included, so its folder limits no longer hold."),
                isOn: Binding(get: { on }, set: { send(.sandbox($0, on: row, botId: botId)) }))
                .disabled(!row.editable || busy)
                .transition(.opacity)
            if on, row.sandboxSupport == .partial, !row.sandboxGaps.isEmpty {
                Text(L10n.tr(L10n.fill("Not held on {computer}: {reason}", ["computer": row.computer, "reason": row.sandboxGaps])))
                    .font(.caption).foregroundStyle(Palette.secondary)
            }
        } else if row.runsUnsandboxed {
            Text(phrase("{computer} can't run the sandbox: its commands run as its user, without one."))
                .font(.caption).foregroundStyle(Palette.attention)
        }
    }

    private func grantSwitch(_ kind: RemoteGrant.Kind, _ title: String, detail: String, _ shown: RemoteGrant) -> some View {
        SwitchRow(title, detail: phrase(detail), isOn: Binding(get: { shown[kind] }, set: { on in
            send(.toggle(kind, to: on, on: row, botId: botId))
        }))
        // A toggle that is on can always be lowered; Use the computer is raised only where that screen can be used.
        .disabled(!row.editable || busy || (!shown[kind] && !row.canRaise(kind)))
    }

    // MARK: folders

    private func folders(_ shown: RemoteGrant) -> some View {
        VStack(alignment: .leading, spacing: Space.s6) {
            HStack(spacing: Space.s8) {
                Text(L10n.tr("Folders")).font(.subheadline.weight(.medium)).foregroundStyle(Palette.text)
                Spacer(minLength: Space.s8)
                IconButton("Add folder", systemImage: "plus") { ask(.add) }
                    .disabled(!row.editable || busy)
            }
            ForEach(shown.folders, id: \.self) { folder in
                HStack(spacing: Space.s8) {
                    Image(systemName: "folder").font(.caption).foregroundStyle(Palette.secondary)
                    Text(verbatim: folder)
                        .font(.subheadline.monospaced()).foregroundStyle(Palette.secondary)
                        .lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: Space.s8)
                    IconButton("Remove folder", systemImage: "minus.circle") {
                        send(.removing(folder, on: row, botId: botId))
                    }
                    .disabled(!row.editable || busy)
                }
            }
        }
        .padding(.leading, Self.badge + Space.s8)
        .transition(.opacity)
    }

    // MARK: jobs

    private var jobs: some View {
        VStack(alignment: .leading, spacing: Space.s6) {
            Text(L10n.tr("Now")).font(.subheadline.weight(.medium)).foregroundStyle(Palette.text)
            ForEach(row.running) { job in
                HStack(spacing: Space.s8) {
                    VStack(alignment: .leading, spacing: Space.s2) {
                        Text(verbatim: job.command).font(.subheadline.monospaced()).foregroundStyle(Palette.text).lineLimit(2)
                        if !job.cwd.isEmpty {
                            Text(verbatim: job.cwd).font(.caption).foregroundStyle(Palette.tertiary).lineLimit(1).truncationMode(.middle)
                        }
                    }
                    Spacer(minLength: Space.s8)
                    if stopping.contains(job.id) {
                        Spinner(size: 12).frame(width: 36, height: 36)
                    } else {
                        IconButton("Stop", systemImage: "stop.fill") { stopJob(job) }
                            .disabled(!row.editable)
                    }
                }
            }
        }
        .padding(.leading, Self.badge + Space.s8)
        .transition(.opacity)
    }

    // MARK: actions

    /// On first asks for a folder (the computer is turned on with Files there); off gives up every grant.
    private func switchTo(_ on: Bool) {
        if on { ask(.switchOn) } else { send(.switchOff(row, botId: botId)) }
    }

    private func ask(_ kind: FolderAsk) {
        typed = ""
        asking = kind
    }

    /// A toggle: one that asks for more from a cloud computer waits for Allow on the warning.
    private func send(_ next: BotComputerChange) {
        if cloudWarning != nil, next.asksMore { warned = next } else { apply(next) }
    }

    private func apply(_ next: BotComputerChange) {
        busy = true
        error = nil
        Task {
            error = await change(next)
            busy = false
        }
    }

    private func stopJob(_ job: RemoteJob) {
        stopping.insert(job.id)
        Task {
            error = await stop(job)
            stopping.remove(job.id)
        }
    }
}
