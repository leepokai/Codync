import CodyncKit
import SwiftUI

private struct BrowserDetails: Decodable, Sendable {
    struct Tab: Decodable, Identifiable, Sendable {
        let id: String
        let site: String?
    }
    let open: Bool
    let instance: String?
    let inactiveSeconds: Int?
    let tabs: [Tab]?
}

extension BotStore {
    fileprivate func inspectBrowser(_ id: String) async throws -> BrowserDetails {
        try await withLink { try await $0.call("browserSession", ["botId": id]) }
    }

    fileprivate func browserTitle(_ id: String) -> String {
        if let chat = bots[id] { return chat.name }
        for bot in bots.values {
            if let task = bot.work.first(where: { $0.thread == id }) {
                return bot.plain ? task.title : "\(bot.name) · \(task.title)"
            }
        }
        return L10n.tr("Thread")
    }
}

/// Every computer's open browsers, a card for each computer, on a page of the Extensions tab; `open` pushes one's own page
/// (`BrowserSessionView`).
public struct BrowserManager: View {
    @Environment(AccountStore.self) private var accounts
    private let open: (BotReference) -> Void

    public init(open: @escaping (BotReference) -> Void) { self.open = open }

    public var body: some View {
        Group {
            if accounts.computers.isEmpty {
                EmptyState(title: "No computer yet", systemImage: "globe").background(Palette.background)
            } else {
                CardForm {
                    ForEach(accounts.computers) { computer in
                        if let store = accounts.store(for: computer.id) { section(store) }
                    }
                }
                .scrollEdgeEffectStyle(.soft, for: .top)
            }
        }
        .tracked(.screenViewed(.browserSessions))
    }

    private func section(_ store: BotStore) -> some View {
        let online = store.shownConnection == .online
        let browser = online ? store.hello?.browser : nil
        let rows = browser?.supported == true ? browser?.open : nil
        return CardSection(store.hostName, footer: rows == nil ? nil : browser?.stateLine) {
            if let rows {
                if let failure = browser?.failure {
                    HStack {
                        Text(L10n.tr(failure)).foregroundStyle(Palette.danger).frame(maxWidth: .infinity, alignment: .leading)
                        IconButton("Try again", systemImage: "arrow.clockwise") { store.installBrowser() }
                    }
                }
                if rows.isEmpty { Text(L10n.tr("No open browsers")).foregroundStyle(Palette.secondary) }
                ForEach(rows, id: \.botId) { row in
                    Button { open(BotReference(accountId: nil, computerId: store.computer.id, botId: row.botId)) } label: {
                        BrowserRow(title: store.browserTitle(row.botId), browser: row)
                    }
                    .buttonStyle(.plain)
                }
            } else {
                Text(L10n.tr(online ? "Unavailable" : "Offline")).foregroundStyle(Palette.secondary)
            }
        }
    }
}

/// An open browser in its computer's card: whose it is, over the site it is on and who has it.
private struct BrowserRow: View {
    let title: String
    let browser: BrowserState.Open

    var body: some View {
        HStack(spacing: Space.s12) {
            Image(systemName: "globe").font(.system(size: 17)).frame(width: 26)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(title)
                Text(browser.label).font(.footnote).foregroundStyle(browser.needsYou ? Palette.attention : Palette.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
        }
        .foregroundStyle(Palette.text)
        .contentShape(Rectangle())
    }
}

private extension BrowserState {
    /// What the browser there is ready for; nil once it failed, which its card says.
    var stateLine: String? {
        if failure != nil { return nil }
        if let downloading { return L10n.fill(L10n.tr("Downloading the browser: {percent}%"), ["percent": "\(downloading)"]) }
        return setup.state == "missing" ? "Not installed" : "Ready"
    }
}

struct BrowserStop: View {
    let id: String
    let store: BotStore
    @State private var confirming = false
    @State private var rows: [BrowserState.Open] = []

    var body: some View {
        IconButton("Close the browser", systemImage: "power") {
            guard let current = store.openBrowser(id) else { return }
            rows = current.ownerId == nil ? [current] : (store.hello?.browser?.open ?? []).filter { $0.ownerId == current.ownerId }
            confirming = true
        }
        .disabled(store.isOffline)
        .confirmation("Close all tabs?", isPresented: $confirming, message: rows.map { store.browserTitle($0.botId) }.joined(separator: " · ")) {
            [DialogAction("Close all tabs", destructive: true) { store.stopBrowser(id, rows: rows) }]
        }
    }
}

/// One open browser, pushed over the list, and back to it once the browser is closed or its computer can't be reached.
public struct BrowserSessionView: View {
    @Environment(AccountStore.self) private var accounts
    @Environment(\.dismiss) private var dismiss
    private let place: BotReference

    public init(_ place: BotReference) { self.place = place }

    public var body: some View {
        ZStack {
            Palette.background.ignoresSafeArea()
            if let store = accounts.store(for: place.computerId), store.shownConnection == .online, let row = store.openBrowser(place.botId) {
                BrowserInspector(store: store, row: row).id(row.instance)
            } else {
                Color.clear.onAppear { dismiss() }
            }
        }
    }
}

/// Only the browser opened is inspected. Watching it requires a separate tap.
private struct BrowserInspector: View {
    let store: BotStore
    let row: BrowserState.Open
    @State private var details: BrowserDetails?
    @State private var failed = false
    @State private var watching = false
    @State private var revision = 0
    @State private var selected: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s12) {
            Text(row.label)
            if row.control == .elsewhere { Text(L10n.tr("In another conversation")) }
            if failed { Text(L10n.tr("Unavailable")) }
            else if let details {
                if !details.open { Text(L10n.tr("The browser is closed.")) }
                if let seconds = details.inactiveSeconds { Text("\(L10n.tr("Idle")) · \(seconds)s") }
                if let instance = details.instance, instance == row.instance,
                   let target = details.tabs?.first(where: { $0.id == selected }) ?? details.tabs?.first {
                    Button(L10n.tr("Close tab"), systemImage: "xmark", role: .close) {
                        Task {
                            await store.closeBrowserTab(row.botId, instance: instance, tab: target.id)
                            selected = nil
                            revision += 1
                        }
                    }
                    .labelStyle(.iconOnly)
                    .buttonStyle(IconButtonStyle())
                    .help(L10n.tr("Close tab"))
                    .disabled(row.control != .bot || store.isOffline)
                }
                ScrollView {
                    VStack(alignment: .leading, spacing: Space.s12) {
                        ForEach(Array((details.tabs ?? []).enumerated()), id: \.element.id) { index, tab in
                            Button {
                                selected = tab.id
                            } label: {
                                HStack {
                                    Text("\(index + 1) · \(tab.site ?? L10n.tr("Blank page"))")
                                    if index == 0 { Text(L10n.tr("Current")) }
                                    if tab.id == (selected ?? details.tabs?.first?.id) { Image(systemName: "checkmark") }
                                }
                            }
                            .buttonStyle(PressScale())
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
            } else { Spinner(size: 18) }
            Spacer()
        }
        .padding(Space.s16)
        .navigationTitle(store.browserTitle(row.botId))
        .navigationSubtitle(store.hostName)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Group {
                    BrowserStop(id: row.botId, store: store)
                    IconButton("Refresh", systemImage: "arrow.clockwise") { revision += 1 }
                    IconButton("Watch", systemImage: "eye") { watching = true }
                }
                .environment(\.inSystemBar, true)
            }
        }
        .task(id: revision) {
            failed = false
            do {
                let value = try await store.inspectBrowser(row.botId)
                guard !Task.isCancelled else { return }
                if details?.instance != value.instance || value.tabs?.contains(where: { $0.id == selected }) != true { selected = nil }
                details = value
            } catch { if !Task.isCancelled { failed = true } }
        }
        .onChange(of: watching) { if !watching { revision += 1 } }
        .onChange(of: row) { revision += 1 }
        .codyncSheet(isPresented: $watching) {
            BrowserView(id: row.botId, name: store.browserTitle(row.botId), watching: true).environment(store)
        }
    }
}
