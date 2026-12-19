import Foundation
import UIKit

/// The app's own files (the mirror cache, the Live Activities' icons) written off the main thread, one after another in
/// the order they were asked, each with background time until it's done: the system kills an app whose main thread is
/// still writing when it suspends (a cache saved as the app left the foreground did).
enum BackgroundWrite {
    private static let queue = DispatchQueue(label: "com.pokai.Codync.background-write", qos: .utility)

    /// Runs `work` after every write asked before it, then `done` on the main thread, for what reads the files back.
    @MainActor static func enqueue(
        _ name: String,
        _ work: @escaping @Sendable () -> Void,
        then done: @escaping @MainActor @Sendable () -> Void = {}
    ) {
        let time = BackgroundTime(name)
        queue.async {
            work()
            Task { @MainActor in
                done()
                time.end()
            }
        }
    }

    /// Waits for every write asked so far: before an account's files are erased (a late write would bring them back),
    /// and in tests that read what was written.
    static func flush() {
        queue.sync {}
    }
}

/// Background time asked of the system for one write, given back when it ends or the time runs out.
@MainActor private final class BackgroundTime {
    private var id = UIBackgroundTaskIdentifier.invalid

    init(_ name: String) {
        id = UIApplication.shared.beginBackgroundTask(withName: name) { [weak self] in
            MainActor.assumeIsolated { self?.end() }
        }
    }

    func end() {
        guard id != .invalid else { return }
        UIApplication.shared.endBackgroundTask(id)
        id = .invalid
    }
}
