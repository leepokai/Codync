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

/// Only the selected conversation is inspected. Watching it requires a separate tap.
public struct BrowserManager<AccountButton: View>: View {
    @Environment(AccountStore.self) private var accounts
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var place: BotReference?

    private let accountButton: AccountButton

    public init(@ViewBuilder accountButton: () -> AccountButton) {
        self.accountButton = accountButton()
    }

    public var body: some View {
        VStack(spacing: 0) {
            if let place, let store = accounts.store(for: place.computerId),
               store.shownConnection == .online, let row = store.openBrowser(place.botId) {
                BrowserInspector(store: store, row: row) { self.place = nil }
                    .id(place)
                    .transition(.move(edge: .trailing))
            } else {
                NavigationStack {
                    ScrollView {
                        VStack(alignment: .leading, spacing: Space.s16) {
                            if accounts.computers.isEmpty { Text(L10n.tr("No computer yet")) }
                            ForEach(accounts.computers, id: \.id) { computer in
                                if let store = accounts.store(for: computer.id) { rows(store) }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(Space.s16)
                    }
                    .background(Palette.background)
                    .listTitle(L10n.tr("Browser"), over: .words(accounts.connectionSummary(hidden: "")))
                    .toolbar { ToolbarItem(placement: .topBarLeading) { accountButton } }
                }
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: place)
    }

    @ViewBuilder private func rows(_ store: BotStore) -> some View {
        Text(store.hostName).font(.headline).accessibilityAddTraits(.isHeader)
        if store.shownConnection != .online {
            Text(L10n.tr("Offline")).foregroundStyle(Palette.secondary)
        } else if let browser = store.hello?.browser, browser.supported, let open = browser.open {
            if open.isEmpty { Text(L10n.tr("No open browsers")).foregroundStyle(Palette.secondary) }
            ForEach(open, id: \.botId) { row in
                Button {
                    place = BotReference(accountId: nil, computerId: store.computer.id, botId: row.botId)
                } label: {
                    VStack(alignment: .leading, spacing: Space.s4) {
                        Text(store.browserTitle(row.botId))
                        Text(row.label).font(.subheadline).foregroundStyle(row.needsYou ? Palette.attention : Palette.secondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(PressScale())
            }
        } else {
            Text(L10n.tr("Unavailable")).foregroundStyle(Palette.secondary)
        }
    }
}

private struct BrowserInspector: View {
    let store: BotStore
    let row: BrowserState.Open
    let back: () -> Void
    @State private var details: BrowserDetails?
    @State private var failed = false
    @State private var watching = false
    @State private var revision = 0
    @State private var selected: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s12) {
            HStack {
                BackButton(action: back)
                Text(store.hostName).lineLimit(1)
                Spacer()
                IconButton("Refresh", systemImage: "arrow.clockwise") { revision += 1 }
                IconButton("Watch", systemImage: "eye") { watching = true }
            }
            Text(store.browserTitle(row.botId)).font(.headline)
            Text(row.label)
            if row.control == .elsewhere { Text(L10n.tr("In another conversation")) }
            if failed { Text(L10n.tr("Unavailable")) }
            else if let details {
                if !details.open { Text(L10n.tr("The browser is closed.")) }
                if let seconds = details.inactiveSeconds { Text("\(L10n.tr("Idle")) · \(seconds)s") }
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
        .task(id: revision) {
            failed = false
            do {
                let value = try await store.inspectBrowser(row.botId)
                guard !Task.isCancelled else { return }
                if details?.instance != value.instance { selected = nil }
                details = value
            } catch { if !Task.isCancelled { failed = true } }
        }
        .onChange(of: row) { revision += 1 }
        .codyncSheet(isPresented: $watching) {
            BrowserView(id: row.botId, name: store.browserTitle(row.botId), watching: true).environment(store)
        }
    }
}
