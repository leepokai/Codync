import CodyncKit
import SwiftUI

/// The Computer page's Other computers, under the bot's own computer: each of the user's other computers in this
/// computer's networks, with a switch that turns it on for this bot (`BotComputerRow`). The host asks those computers
/// and owns every rule; this shows what it answers, and asks again when it says a row changed (`botComputers` event).
struct OtherComputersSection: View {
    let botId: String
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var state = OtherComputersState.loading
    @State private var showsNetwork = false

    /// What makes the list read again: the host saying it changed, or the link coming back.
    private struct ReadKey: Hashable {
        var changes: Int
        var online: Bool
    }

    private var readKey: ReadKey {
        ReadKey(changes: model.botComputersReload[botId, default: 0], online: model.connection == .online)
    }

    var body: some View {
        if state != .unsupported {
            CardSection("Other computers") {
                content
                    .animation(Motion.reduced(Motion.layout, reduceMotion), value: state)
            }
            .task(id: readKey) { await read() }
            .codyncSheet(isPresented: $showsNetwork) { NetworkPage(inSheet: true).environment(model) }
        }
    }

    @ViewBuilder private var content: some View {
        switch state {
        case .loading, .unsupported:
            LoadingRow().padding(.vertical, Space.s4)
        case let .failed(message):
            HStack(alignment: .firstTextBaseline, spacing: Space.s8) {
                Text(L10n.tr(message)).font(.subheadline).foregroundStyle(Palette.danger).textSelection(.enabled)
                Spacer(minLength: Space.s4)
                IconButton("Try again", systemImage: "arrow.clockwise") { Task { await read() } }
            }
        case let .loaded(list) where !list.inNetwork:
            VStack(alignment: .leading, spacing: Space.s8) {
                Text(L10n.tr("Add this computer to a network to let its bots work on other computers."))
                    .font(.subheadline).foregroundStyle(Palette.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Button { showsNetwork = true } label: {
                    HStack(spacing: Space.s6) {
                        Image.codyncNetwork.renderingMode(.template).resizable().scaledToFit().frame(width: 16, height: 16)
                        Text(L10n.tr("Network"))
                    }
                }
                .buttonStyle(SecondaryButtonStyle(compact: true))
            }
        case let .loaded(list) where list.computers.isEmpty:
            Text(L10n.tr("No other computers in this computer's networks yet."))
                .font(.subheadline).foregroundStyle(Palette.secondary)
        case let .loaded(list):
            VStack(alignment: .leading, spacing: Space.s16) {
                ForEach(list.computers) { row in
                    BotComputerRow(botId: botId, row: row, cloudWarning: cloudWarning(list), change: change, stop: { await stop($0, on: row) })
                }
            }
        }
    }

    /// Said before a bot of a cloud computer gets more on another one; nil on the user's own computer.
    private func cloudWarning(_ list: BotComputers) -> String? {
        guard list.cloud || model.cloudHosting != nil else { return nil }
        return BotComputers.cloudWarning(home: model.hostName, provider: model.cloudHosting?.providerName)
    }

    private func read() async {
        do {
            state = .loaded(try await model.botComputers(botId))
        } catch is CancellationError {
            return
        } catch {
            // A list already shown stays while a later read fails; the row's own change reports its errors.
            if case .loaded = state, model.connection != .online { return }
            state = .failure(error.localizedDescription)
        }
    }

    /// Sends `change`; the list comes back as it stands after it. The host's reason, when it refused.
    private func change(_ change: BotComputerChange) async -> String? {
        do {
            state = .loaded(try await model.setBotComputer(change))
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    private func stop(_ job: RemoteJob, on row: BotComputer) async -> String? {
        do {
            try await model.stopRemoteWork(botId: botId, computer: row.computer, job: job.id)
            await read()
            return nil
        } catch {
            return error.localizedDescription
        }
    }
}
