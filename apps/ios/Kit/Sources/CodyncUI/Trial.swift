import Foundation

/// A probe's switch: a launch argument `-try-<name> YES`.
public enum Trial {
    public static func without(_ name: String) -> Bool { UserDefaults.standard.bool(forKey: "try-" + name) }
}
