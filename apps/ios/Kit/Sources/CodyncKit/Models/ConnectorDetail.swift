import Foundation

// What a connector's detail sheet shows and what its Connect does (CodyncUI ConnectorDetail.swift, desktop
// connector-detail.ts, Android ConnectorDetailState.kt): read from what is installed and the catalog entry only, so
// opening it never installs, signs in or checks anything.

/// The connection's state, as the sheet's card says it.
public enum ConnectorStatus: Equatable, Sendable {
    case connected
    case needsSignIn
    case needsRuntime(String)
    case notConnected

    /// `failed`: a Connect on the sheet failed, so a connector it saved isn't connected yet.
    public init(installed: InstalledConnector?, option: MarketConnector.InstallOption?, failed: Bool = false) {
        if installed?.needsSignIn == true {
            self = .needsSignIn
        } else if installed != nil && !failed {
            self = .connected
        } else if let runtime = option?.missing {
            self = .needsRuntime(runtime)
        } else {
            self = .notConnected
        }
    }

    /// Whether Connect is off: the way to run needs a runtime the computer lacks, or keys are missing. After a failed
    /// try, Connect with nothing typed tries the connector it saved again.
    public func blocksConnect(option: MarketConnector.InstallOption?, values: [String: String], settingUp: Bool,
                              installed: InstalledConnector?) -> Bool {
        if case .needsRuntime = self { return true }
        let retrying = installed != nil && values.values.allSatisfy(\.isEmpty)
        return settingUp && option?.complete(values) != true && !retrying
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

/// What a Connect tap does: show where it runs and its keys, install, or sign in / finish the saved connector.
public enum ConnectAction: Equatable, Sendable {
    case setUp
    case install(MarketConnector.InstallOption)
    case settle(InstalledConnector)

    /// `connector_connect_tapped`'s `step`.
    public var step: AnalyticsEvent.ConnectStep {
        switch self {
        case .setUp: .setup
        case .install: .install
        case let .settle(c): c.connectSignsIn ? .signIn : .install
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

    /// What Connect does next; nil when there is no way to run it. `reinstall`: a Connect on the sheet installed it and
    /// then failed, so the next one installs again (the host keeps the connector it saved unless new values or another
    /// way to run it come in). One installed before the sheet opened is only signed in or checked again, never
    /// replaced by the sheet's way to run.
    func connectAction(installed: InstalledConnector?, option: InstallOption?, settingUp: Bool, reinstall: Bool) -> ConnectAction? {
        if let installed, !reinstall { return .settle(installed) }
        guard let option else { return nil }
        if !settingUp && needsSetup(option) { return .setUp }
        return .install(option)
    }
}

public extension MarketConnector.InstallOption {
    /// Whether its required keys all have a value, typed or default.
    func complete(_ values: [String: String]) -> Bool {
        !inputs.contains { $0.required && (values[$0.name] ?? $0.default ?? "").isEmpty }
    }
}
