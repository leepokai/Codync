import CodyncKit
import CodyncUI
import SwiftUI

/// Computer management: every computer this iPhone can use or ask for — paired here and in the
/// account, merged by computer ID — and the way to pair another.
struct ComputersView: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(\.dismissModal) private var dismissModal
    @State private var addingComputer = false
    @State private var confirmForget: Computer?
    @State private var confirmRevoke: CloudComputer?
    @State private var access: AccessTarget?

    var body: some View {
        // One card per computer, so each one's rows read as its own.
        CardForm {
            ForEach(accounts.computers) { computer in
                if let store = accounts.store(for: computer.id) {
                    CardSection {
                        ComputerRows(store: store, inAccount: cloudComputer(computer.id),
                                     openScreen: { closeSheet { store.screenRequest = ScreenRequest() } },
                                     openMarketplace: { closeSheet { app.marketplace = store.computer.id } },
                                     ask: cloudComputer(computer.id).map { c in { access = AccessTarget(computer: c) } },
                                     revoke: cloudComputer(computer.id).flatMap { c in c.isGranted ? { confirmRevoke = c } : nil },
                                     remove: { confirmForget = computer })
                    }
                }
            }
            ForEach(accountOnly) { computer in
                CardSection {
                    if accounts.isOlderCopy(computer) {
                        OlderCopyRow(computer: computer)
                    } else {
                        AccountComputerRow(computer: computer, ticket: accounts.pendingAccess[computer.computerId],
                                           ask: { access = AccessTarget(computer: computer) },
                                           revoke: { confirmRevoke = computer })
                    }
                }
            }
            CardSection(footer: app.account.isSignedIn
                        ? "Computers in your account need your OK on the computer before this iPhone can use them."
                        : "Each bot runs on its own computer. Sign in to see the computers in your account.") {
                Button {
                    addingComputer = true
                } label: {
                    Label(L10n.tr("Pair a computer"), systemImage: "qrcode.viewfinder")
                        .foregroundStyle(Palette.text)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            if let cloudMachine = accounts.cloudMachine { CloudComputerSection(store: cloudMachine) }
        }
        .refreshable { await refreshCloud() }
        .page("Computer management", icon: "gearshape")
        .tracked(.screenViewed(.computers))
        .task { await refreshCloud() }
        .codyncSheet(isPresented: $addingComputer) {
            PairingView(inModal: true)
        }
        .codyncSheet(item: $access) { target in
            AccessRequestView(computer: target.computer, pending: accounts.pendingAccess[target.id])
        }
        .confirmation(L10n.tr("Remove {name}?").replacingOccurrences(of: "{name}", with: confirmForget?.name ?? ""),
                      isPresented: Binding(get: { confirmForget != nil }, set: { if !$0 { confirmForget = nil } }),
                      message: "Its bots and conversations stay on that computer. You can pair again any time.") {
            // Taken now: the system dialog clears `confirmForget` before it runs the action.
            let target = confirmForget
            return [DialogAction("Remove", destructive: true) {
                if let c = target { Task { await app.removeComputer(c.id) } }
            }]
        }
        .confirmation(L10n.fill(L10n.tr("Revoke this iPhone's access to {name}?"), ["name": confirmRevoke?.name ?? ""]),
                      isPresented: Binding(get: { confirmRevoke != nil }, set: { if !$0 { confirmRevoke = nil } }),
                      message: "You can ask for access again; the computer will show a new code to confirm.") {
            // Taken now: the system dialog clears `confirmRevoke` before it runs the action.
            let target = confirmRevoke
            return [DialogAction("Revoke", destructive: true) {
                if let c = target { Task { await app.revokeAccess(c.computerId) } }
            }]
        }
        // What failed here (removing, revoking, refreshing) shows over this sheet, not under it at the root,
        // where the same error clears with this one.
        .notice("Something went wrong", isPresented: Binding(
            get: { accounts.lastError != nil }, set: { if !$0 { accounts.lastError = nil } }
        ), message: accounts.lastError)
    }

    private struct AccessTarget: Identifiable {
        let computer: CloudComputer
        var id: ComputerID { computer.computerId }
    }

    private func refreshCloud() async {
        await accounts.refreshCloud()
        await accounts.cloudMachine?.refresh()
    }

    private func cloudComputer(_ id: ComputerID) -> CloudComputer? {
        accounts.cloudComputers.first { $0.computerId == id }
    }

    /// Account computers this iPhone isn't set up for yet.
    private var accountOnly: [CloudComputer] {
        accounts.cloudComputers.filter { c in !accounts.computers.contains { $0.id == c.computerId } }
    }

    /// The marketplace and screen open over the app, once this sheet has slid away.
    private func closeSheet(then open: @escaping @MainActor () -> Void) {
        dismissModal()
        Task {
            try? await Task.sleep(for: .milliseconds(450))
            open()
        }
    }
}

/// A computer this iPhone can use, as the rows of its card: its connection and whether it's in the account,
/// then Extensions, Voice chat (its keys live on the computer), Computer use and Remote screen (what it can do, and why not), Network, MCP access (list and revoke),
/// how long it keeps threads, whether a message out of usage resends when a limit resets, whether it sends push alerts here,
/// how it's reached, the Codync it runs (and its update) and, for a stale pairing, Remove.
private struct ComputerRows: View {
    let store: BotStore
    let inAccount: CloudComputer?
    let openScreen: () -> Void
    /// Agents, connectors and skills installed on this computer.
    let openMarketplace: () -> Void
    let ask: (() -> Void)?
    /// Set when this iPhone's access to the computer can be revoked.
    let revoke: (() -> Void)?
    let remove: () -> Void
    @Environment(AccountStore.self) private var accounts
    @State private var coloring = false
    @State private var renaming = false
    @State private var newName = ""
    @State private var voiceSettings = false
    @State private var networkSheet = false
    @State private var mcpSheet = false

    var body: some View {
        summary
        if store.connection == .online {
            Button(action: openMarketplace) { RowLabel("Extensions", systemImage: "square.grid.2x2", chevron: true) }
                .buttonStyle(.plain)
            Button { voiceSettings = true } label: { RowLabel("Voice chat", systemImage: "waveform", chevron: true) }
                .buttonStyle(.plain)
            if let screen = store.screen {
                let use = screen.capabilityRow(.computerUse), remote = screen.capabilityRow(.remoteScreen)
                if let use { CapabilityRow("Computer use", systemImage: "cursorarrow.motionlines", value: use.value, why: use.why) }
                // Nothing to open where it can't be viewed.
                let opens = remote.map { $0.value == "Ready" || $0.value == "Partial" } ?? true
                Button(action: openScreen) {
                    CapabilityRow("Remote screen", systemImage: "display", value: remote?.value, why: remote?.why, chevron: opens)
                }
                .buttonStyle(.plain)
                .disabled(!opens)
                .accessibilityIdentifier("computer.remoteScreen")
            }
            if showsNetwork {
                Button { networkSheet = true } label: { RowLabel("Network", image: .codyncNetwork, chevron: true) }
                    .buttonStyle(.plain)
            }
            if store.hello?.mcpAccess == true {
                Button { mcpSheet = true } label: { RowLabel("MCP access", systemImage: "key", chevron: true) }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("computer.mcpAccess")
            }
            if store.hello?.threadKeepDays != nil { ThreadKeepRow(store: store) }
            if let on = store.autoResend { AutoResendRow(store: store, on: on) }
        }
        ComputerNotificationsRow(store: store)
        ComputerConnectionRow(store: store)
        AddToAccountRow(store: store)
        // Kept while an update asked from here restarts the computer: its spinner says it's updating.
        if store.connection == .online || store.isUpdating, store.hello != nil {
            CodyncVersionRow(store: store)
        }
        if accounts.isStale(store.computer.id), inAccount == nil {
            Button(action: remove) { RowLabel("Remove", systemImage: "trash", tint: Palette.danger) }
                .buttonStyle(.plain)
        }
    }

    /// Name, connection, and an access request when this iPhone can't reach the computer.
    private var summary: some View {
        VStack(alignment: .leading, spacing: Space.s6) {
            HStack(spacing: Space.s10) {
                ComputerBadge(store.computer, size: 32)
                Text(store.hostName).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if inAccount != nil {
                    Image(systemName: "person.crop.circle.badge.checkmark")
                        .foregroundStyle(Palette.tertiary)
                        .accessibilityLabel(L10n.tr("In your account"))
                }
            }
            if let hosting = store.cloudHosting { CloudHostingLine(hosting) }
            connectionDetail
            if store.isUnreachable, let ask {
                Button(L10n.tr(accounts.pendingAccess[store.computer.id] == nil ? "Ask for access" : "Show code"), action: ask)
                    .buttonStyle(.secondary)
            }
        }
        .contentShape(Rectangle())
        .contextActions {
            var items = [
                MenuItem("Color", icon: "paintpalette") { coloring = true },
            ]
            if store.canRename {
                items.append(MenuItem("Rename…", icon: "pencil") {
                    newName = store.hostName
                    renaming = true
                })
            }
            if store.connection == .online {
                items.append(MenuItem("Extensions", icon: "square.grid.2x2", action: openMarketplace))
                items.append(MenuItem("Voice chat", icon: "waveform") { voiceSettings = true })
            }
            if store.screen != nil, store.connection == .online {
                items.append(MenuItem("Remote screen", icon: "display", action: openScreen))
            }
            if store.connection == .online, showsNetwork {
                items.append(MenuItem("Network", image: .codyncNetwork) { networkSheet = true })
            }
            if let revoke {
                items.append(MenuItem("Revoke this iPhone's access", icon: "lock.slash", destructive: true, divider: true, action: revoke))
            }
            if inAccount == nil {
                items.append(MenuItem("Remove", icon: "trash", destructive: true, divider: revoke == nil, action: remove))
            }
            return items
        }
        .textPrompt("Computer name", isPresented: $renaming, message: "Leave it empty to use the hostname.",
                      field: DialogField("Name", text: $newName)) {
            [DialogAction("Save") { store.setComputerName(newName.trimmingCharacters(in: .whitespacesAndNewlines)) }]
        }
        .onChange(of: newName) {
            let limited = CloudMachineStore.limited(newName)
            if limited != newName { newName = limited }
        }
        .codyncSheet(isPresented: $voiceSettings) { VoiceChatSettingsView().environment(store) }
        .codyncSheet(isPresented: $networkSheet) { NetworkSheet().environment(store) }
        .codyncSheet(isPresented: $mcpSheet) { McpAccessSheet().environment(store) }
        .codyncOverlay(isPresented: $coloring) { close in
            ZStack {
                Palette.scrim.ignoresSafeArea().onTapGesture(perform: close)
                SwatchPanel(selected: store.computer.color) { id in
                    close()
                    accounts.setColor(store.computer.id, id)
                }
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.xl, style: .continuous))
                .shadow(color: Palette.shadow, radius: 24, y: 10)
            }
            .accessibilityAddTraits(.isModal)
        }
    }

    private var connectionDetail: some View {
        Text(detail).font(.footnote)
            .foregroundStyle(store.isUnreachable ? Palette.warning : Palette.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }

    /// In a network of the user's computers, or cloud assistants on (hosts before it say nothing).
    private var showsNetwork: Bool { store.network?.hasContent == true }

    private var detail: String {
        guard store.connection == .online else { return L10n.tr(accounts.statusText(store)) }
        let count = store.roster.count
        let bots = L10n.fill(L10n.tr(count == 1 ? "{count} bot" : "{count} bots"), ["count": "\(count)"])
        let route = store.hostRoute.map { L10n.tr(RelayCopy.routeLabel($0, cloud: store.computer.cloud)) }
        return [bots, route].compactMap(\.self).joined(separator: " · ")
    }
}

/// The Codync a computer runs, and its update when one is due (`HostVersionLine`).
private struct CodyncVersionRow: View {
    let store: BotStore
    /// Moved on when an update asked from here runs out of time, so one that never finished is offered again.
    @State private var now = Date.now

    var body: some View {
        if let line = store.hostVersionLine(now: max(now, .now)) {
            HStack(spacing: Space.s12) {
                Image(systemName: "arrow.down.circle").font(.system(size: 17)).frame(width: 26)
                VStack(alignment: .leading, spacing: Space.s2) {
                    HStack(spacing: Space.s8) {
                        Text(verbatim: "Codync")
                        Text(verbatim: line.version).foregroundStyle(Palette.secondary).monospacedDigit()
                    }
                    if !line.detail.isEmpty {
                        Text(line.detail.map { L10n.tr($0) }.joined(separator: " "))
                            .font(.footnote)
                            .foregroundStyle(line.warns ? Palette.warning : Palette.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                switch line.accessory {
                case .updating: Spinner(size: 16)
                case let .button(title): Button(L10n.tr(title), action: store.requestHostUpdate).buttonStyle(.primary)
                case nil: EmptyView()
                }
            }
            .foregroundStyle(Palette.text)
            .animation(Motion.layout, value: line)
            .task(id: store.hostUpdateWaitEnds) {
                guard let ends = store.hostUpdateWaitEnds else { return }
                try? await Task.sleep(for: .seconds(ends.timeIntervalSinceNow))
                now = .now
            }
        }
    }
}

/// The computer color choices: a grid of colored dots, the current one checked.
private struct SwatchPanel: View {
    let selected: String?
    let pick: (String) -> Void

    var body: some View {
        LazyVGrid(columns: Array(repeating: GridItem(.fixed(36), spacing: Space.s10), count: 6), spacing: Space.s10) {
            ForEach(AvatarPalette.colors) { swatch in
                Button { pick(swatch.id) } label: {
                    Circle().fill(swatch.color)
                        .frame(width: 32, height: 32)
                        .overlay {
                            if selected == swatch.id {
                                Image(systemName: "checkmark").font(.caption.weight(.bold)).foregroundStyle(Palette.white)
                            }
                        }
                }
                .buttonStyle(.plain)
                .accessibilityLabel(swatch.label)
                .accessibilityAddTraits(selected == swatch.id ? .isSelected : [])
            }
        }
        .padding(Space.s14)
    }
}

/// How long the computer keeps a thread once it last finished (`threadKeepDays`).
private struct ThreadKeepRow: View {
    let store: BotStore

    var body: some View {
        let days = store.hello?.threadKeepDays ?? 0
        VStack(alignment: .leading, spacing: Space.s4) {
            ValueRow("Delete old threads") {
                ChoicePicker(selection: Binding(get: { days }, set: store.setThreadKeepDays),
                             options: ThreadKeep.choices(with: days).map { ($0, ThreadKeep.label($0)) })
            }
            Text(L10n.tr("Counts from when a thread last finished. Its chat and its own folder are deleted with it."))
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// Whether a message every agent of a bot was out of usage for goes out again once a limit resets (`autoResend`).
private struct AutoResendRow: View {
    let store: BotStore
    let on: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            Toggle(isOn: Binding(get: { on }, set: store.setAutoResend)) {
                RowLabel("Resend when the limit resets", systemImage: "clock.arrow.circlepath")
            }
            .toggleStyle(.codync)
            .accessibilityIdentifier("computer.autoResend")
            Text(L10n.tr("When every agent of a bot is out of usage, its message waits and goes out again once the first limit resets. Off: it tries the agent that recovers first."))
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// System permission gates the computer preference without changing its saved value.
private struct ComputerNotificationsRow: View {
    let store: BotStore
    @Environment(AppStore.self) private var app
    @Environment(\.scenePhase) private var scenePhase
    @State private var allowed: Bool?
    @State private var checked = false

    var body: some View {
        Group {
            let level = store.computer.notificationLevel ?? .important
            // A level the switch can't say keeps its menu while the computer hasn't said whether it has levels;
            // one that said it has none gets the switch, since it ignores the level.
            if allowed == true, store.hello?.notificationLevels == true || (store.hello == nil && !level.fitsSwitch) {
                VStack(alignment: .leading, spacing: Space.s4) {
                    let picker = ChoicePicker(selection: Binding(get: { level }, set: { app.setNotificationLevel(store.computer.id, $0) }),
                                              options: NotificationLevel.allCases.map { ($0, $0.label) }, detail: \.detail)
                        .accessibilityIdentifier("computer.notificationLevel")
                    // A long level name doesn't fit beside the title: the menu moves under it rather than breaking the word.
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: Space.s12) {
                            RowLabel("Push notifications", systemImage: "bell").fixedSize()
                            Spacer(minLength: 0)
                            picker.fixedSize()
                        }
                        VStack(alignment: .trailing, spacing: Space.s8) {
                            RowLabel("Push notifications", systemImage: "bell").frame(maxWidth: .infinity, alignment: .leading)
                            picker
                        }
                    }
                    Text(L10n.tr(level.detail))
                        .font(.footnote)
                        .foregroundStyle(Palette.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            } else if allowed == true {
                Toggle(isOn: Binding(get: { store.computer.notificationLevel != .off },
                                     set: { app.setNotificationLevel(store.computer.id, $0 ? .all : .off) })) {
                    RowLabel("Push notifications", systemImage: "bell")
                }
                .toggleStyle(.codync)
            } else {
                Button {
                    if allowed == false {
                        UIApplication.shared.open(URL(string: UIApplication.openNotificationSettingsURLString)!)
                    } else {
                        Task {
                            allowed = await PushRegistrar.shared.requestAuthorization(from: .settings)
                        }
                    }
                } label: {
                    VStack(alignment: .leading, spacing: Space.s4) {
                        RowLabel("Push notifications", systemImage: "bell", chevron: true)
                        Text(L10n.tr("Turn on notifications in Settings"))
                            .font(.footnote).foregroundStyle(Palette.secondary)
                    }
                }
                .buttonStyle(.plain)
                .disabled(!checked)
            }
        }
        .animation(Motion.layout, value: allowed)
        .task { await refresh() }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { Task { await refresh() } }
        }
    }

    private func refresh() async {
        allowed = await PushRegistrar.shared.isAllowed()
        checked = true
    }
}
