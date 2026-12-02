import Foundation

// What a connector's detail sheet shows (CodyncUI ConnectorDetail.swift, desktop connector-detail.ts, Android
// ConnectorDetail.kt): read from what is installed and the catalog entry only, so opening it never installs,
// signs in or checks anything.

/// The connection's state, as the sheet's card says it.
public enum ConnectorStatus: Equatable, Sendable {
    case connected
    case needsSignIn
    case needsRuntime(String)
    case notConnected

    public init(installed: InstalledConnector?, option: MarketConnector.InstallOption?) {
        if let installed {
            self = installed.needsSignIn ? .needsSignIn : .connected
        } else if let runtime = option?.missing {
            self = .needsRuntime(runtime)
        } else {
            self = .notConnected
        }
    }

    /// `connector_detail_opened`'s `state`.
    public var event: AnalyticsEvent.ConnectorState {
        switch self {
        case .connected: .connected
        case .needsSignIn: .needsSignIn
        case .needsRuntime: .needsRuntime
        case .notConnected: .notConnected
        }
    }
}

public extension MarketConnector {
    /// The installed connector this catalog entry became, if any.
    func installed(in installed: [InstalledConnector]) -> InstalledConnector? {
        installed.first { $0.registryName == name }
    }

    /// The way to run the sheet starts on: the first one this computer can run, else the first.
    var firstRunnable: String {
        (options.first { $0.missing == nil } ?? options.first)?.id ?? ""
    }

    /// Whether Connect first shows a choice of where it runs or keys to fill in, rather than connecting at once.
    func needsSetup(_ option: InstallOption?) -> Bool {
        options.count > 1 || !(option?.inputs.isEmpty ?? true)
    }
}
