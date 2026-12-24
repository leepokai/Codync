import CodyncKit
import Foundation

/// Pins live on this phone only, under `pinnedAgents.{computerId}`, at most 20 (like pinned workflows).
enum PinnedAgents {
    static let limit = 20

    static func key(_ computer: ComputerID) -> String { "pinnedAgents.\(computer)" }

    static func ids(_ computer: ComputerID, defaults: UserDefaults = .standard) -> [String] {
        defaults.stringArray(forKey: key(computer)) ?? []
    }

    static func contains(_ id: String, computer: ComputerID, defaults: UserDefaults = .standard) -> Bool {
        ids(computer, defaults: defaults).contains(id)
    }

    static func toggle(_ id: String, computer: ComputerID, defaults: UserDefaults = .standard) {
        var next = ids(computer, defaults: defaults).filter { $0 != id }
        if !contains(id, computer: computer, defaults: defaults) {
            next.insert(id, at: 0)
            if next.count > limit { next = Array(next.prefix(limit)) }
        }
        defaults.set(next, forKey: key(computer))
    }
}
