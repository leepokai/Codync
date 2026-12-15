import CodyncKit
import Foundation

/// An installed connector's page (InstalledConnectorSheet): its `connectorDetails`, why asking for them failed, and
/// the Reconnect and Remove intents, which go to the host through BotStore. The view renders this and presents the
/// key editor and the sign-in sheet; the desktop's installed-connector.ts holds the same.
@MainActor @Observable
final class InstalledConnectorPageModel {
    /// The sign-in the view runs (it owns the system sign-in sheet); `false` when the user cancelled.
    typealias SignIn = @MainActor (_ id: String) async throws -> Bool

    let id: String
    private let store: BotStore
    private(set) var details: ConnectorDetails?
    private(set) var loading = true
    /// A Reconnect sign-in or Remove is running.
    private(set) var busy = false
    /// Why `connectorDetails` failed; the Connection card shows it as the problem.
    private(set) var requestError: String?
    /// Why the last Reconnect or Remove failed.
    private(set) var actionError: String?
    /// The latest `load`; an older one's answer is dropped.
    private var request = UUID()

    init(id: String, store: BotStore) {
        self.id = id
        self.store = store
    }

    /// The library's entry, shown before the details come in.
    var installed: InstalledConnector? { store.installedConnectors.first { $0.id == id } }
    var name: String { details?.name ?? installed?.name ?? "" }
    var lines: ConnectionLines {
        ConnectionLines(installed: installed, details: details, loading: loading, requestError: requestError)
    }
    var lastError: LastError? { LastError(installed: installed, details: details) }

    /// Asks the host for the page; it starts the connector to list its tools.
    func load() async {
        let request = UUID()
        self.request = request
        loading = true
        details = nil
        requestError = nil
        do {
            let loaded = try await store.connectorDetails(id)
            guard self.request == request else { return }
            details = loaded
            // Its check may have just recorded a refused key: the library's row follows.
            if loaded.needsReconnect != (installed?.needsReconnecting ?? false) { await store.refreshPlugins() }
        } catch {
            guard self.request == request, !(error is CancellationError) else { return }
            requestError = error.localizedDescription
        }
        loading = false
    }

    /// Reconnect's tap. Returns `true` for `.enterKeys`: the view opens the key editor, then calls `keySaved`.
    func reconnect(_ action: ReconnectAction, signIn: @escaping SignIn) -> Bool {
        switch action {
        case .signIn:
            // The sign-in returns once the listing shows it finished (`waitForSignIn`) or the app's callback went
            // to the host (`finishConnectorSignIn`), not on the old signed-in state.
            run { if try await signIn(self.id) { await self.reload() } }
        case .enterKeys:
            return true
        case .checkAgain:
            Task { await reload() }
        }
        return false
    }

    /// After the key editor saved new values: the library's list, then the page again.
    func keySaved() async {
        await reload()
    }

    /// Removes the connector; `removed` runs once the host did (the view closes the page).
    func remove(removed: @escaping @MainActor () -> Void) {
        run {
            try await self.store.removeConnector(self.id)
            removed()
        }
    }

    private func reload() async {
        // Before the refresh's round trip: a second Check again tap in that window is already held.
        loading = true
        await store.refreshPlugins()
        await load()
    }

    private func run(_ work: @escaping @MainActor () async throws -> Void) {
        busy = true
        actionError = nil
        Task {
            do {
                try await work()
            } catch {
                actionError = error.localizedDescription
            }
            busy = false
        }
    }
}
