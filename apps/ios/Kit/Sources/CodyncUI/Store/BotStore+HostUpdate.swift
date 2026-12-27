import CodyncKit
import Foundation

/// An update this phone asked of a computer that's behind (`installHostUpdate`).
public enum HostUpdate: Equatable, Sendable {
    case requested(at: Date)
    case failed(String)
}

/// What the update notice offers for a computer that's behind (`.updateHost`).
public enum HostUpdateOffer: Equatable, Sendable {
    /// Asked within `BotStore.hostUpdateWait`: the computer is updating.
    case updating
    /// The computer updates when asked; `last` is a request that didn't (it failed, or the
    /// computer never came back updated).
    case available(last: HostUpdate?)
    /// Not from here: the notice says how to update it on the computer.
    case unavailable
}

/// The Codync row on a computer's card in Computer management: the version it runs, and an update
/// when one is due (a newer release, or a version too old for this app).
public struct HostVersionLine: Equatable, Sendable {
    /// What the row ends with: a spinner while the computer updates, or the button that asks it to.
    public enum Accessory: Equatable, Sendable {
        case updating
        case button(String)
    }

    public var version: String
    /// Sentences, each its own phrase to translate.
    public var detail: [String]
    /// The detail is a problem: the computer is too old for this app, or its update didn't take.
    public var warns = false
    /// Nil when there's nothing to update, or this phone can't update it.
    public var accessory: Accessory?

    /// `latest` is the latest release the computer found (nil while it doesn't know: then no verdict);
    /// `cloud`: a Codync Cloud computer; `keepsWork`: its bots keep working through the update (`Hello.keepsWork`).
    public static func make(version: String, latest: String?, mismatch: VersionMismatch?, offer: HostUpdateOffer,
                            host: String, os: String?, cloud: Bool = false, keepsWork: Bool = false) -> HostVersionLine {
        let minimum: String? = if case let .updateHost(_, minimum) = mismatch { minimum } else { nil }
        let available = latest.flatMap { AppVersion.isBelow(version, $0) ? $0 : nil }
        let due = minimum.map { "\(host) needs Codync \($0) or newer." } ?? available.map { "Version \($0) is available." }
        switch (offer, due) {
        case (.updating, _):
            return HostVersionLine(version: version, detail: [UpdateNeededText.updating(host: host)], accessory: .updating)
        case (_, nil):
            return HostVersionLine(version: version, detail: latest == nil ? [] : ["Up to date"])
        case let (.available(last?), _?):
            return HostVersionLine(version: version, detail: [UpdateNeededText.notUpdated(last, host: host)], warns: true,
                                   accessory: .button("Try again"))
        case let (.available(nil), due?):
            let keeps = keepsWork ? ["Bots and threads won't be interrupted."] : []
            return HostVersionLine(version: version, detail: [due] + keeps, warns: minimum != nil, accessory: .button("Update"))
        case let (.unavailable, due?):
            return HostVersionLine(version: version, detail: [due, UpdateNeededText.how(os: os, cloud: cloud)], warns: minimum != nil)
        }
    }
}

extension BotStore {
    /// This computer's Codync row at `now`; nil until its `hello` arrives.
    public func hostVersionLine(now: Date = .now) -> HostVersionLine? {
        guard let hello else { return nil }
        return .make(version: hello.version, latest: hello.latestVersion, mismatch: mismatch,
                     offer: hostUpdateOffer(now: now), host: hostName, os: hello.os, cloud: cloudHosting != nil,
                     keepsWork: hello.keepsWork == true)
    }

    /// When an update asked from here stops reading as under way; nil when none was asked.
    public var hostUpdateWaitEnds: Date? {
        if case let .requested(at) = hostUpdate { at + Self.hostUpdateWait } else { nil }
    }

    /// How long an update may take before the notice offers it again.
    static let hostUpdateWait: TimeInterval = 10 * 60
    /// While it updates, `hello` is asked this often, so the notice goes away soon after.
    static let updatingRecheck: Duration = .seconds(5)

    /// Out of reach while an update asked from here installs: the computer restarts on its own, so it
    /// reads as updating, not as a lost connection or access to ask for.
    public var isUpdating: Bool { connection != .online && hostUpdateOffer() == .updating }

    public func hostUpdateOffer(now: Date = .now) -> HostUpdateOffer {
        if case let .requested(at) = hostUpdate, now.timeIntervalSince(at) < Self.hostUpdateWait { return .updating }
        return hello?.canUpdate == true ? .available(last: hostUpdate) : .unavailable
    }

    /// The wait for a cloud update runs (`watchCloudUpdate`): behind this app, this app in front, and the link not on its
    /// way back (a computer that restarts to update drops it, and one asleep isn't updating), so time spent in the
    /// background or reconnecting never counts towards a stall.
    var cloudUpdateWaitRuns: Bool {
        switch connection {
        case .connecting, .computerOffline: false
        default: awaitsCloudUpdate && isActive
        }
    }

    /// Keeps `cloudUpdateStalled` in step with how long `cloudUpdateWaitRuns` has held (#802).
    func watchCloudUpdate() {
        let awaiting = Observations { [weak self] in self?.cloudUpdateWaitRuns ?? false }
        cloudUpdateWatch = Task { [weak self] in
            await Self.stallAfter(.seconds(Self.hostUpdateWait), awaiting) { stalled in
                guard let self, self.cloudUpdateStalled != stalled else { return }
                if stalled { Analytics.shared.capture(.cloudUpdateStalled) }
                Motion.animate { self.cloudUpdateStalled = stalled }
            }
        }
    }

    /// Calls `setStalled(true)` once `awaiting` has stayed true for `wait`, and `setStalled(false)` whenever it
    /// changes: a computer that comes back, or drops the link while it restarts, starts the wait again.
    static func stallAfter(_ wait: Duration, _ awaiting: some AsyncSequence<Bool, Never>,
                           setStalled: @escaping @MainActor (Bool) -> Void) async {
        var last: Bool?
        var timer: Task<Void, Never>?
        for await waits in awaiting where waits != last {
            last = waits
            timer?.cancel()
            setStalled(false)
            if waits {
                timer = Task {
                    try? await Task.sleep(for: wait)
                    if !Task.isCancelled { setStalled(true) }
                }
            }
        }
        timer?.cancel()
    }

    /// Asks the computer to update itself; the notice follows along until its version changes.
    public func requestHostUpdate() {
        Motion.animate { hostUpdate = .requested(at: .now) }
        Task {
            do {
                try await withLink { try await $0.installHostUpdate() }
            } catch {
                Motion.animate { hostUpdate = .failed(error.localizedDescription) }
            }
        }
    }
}
