import CodyncKit

/// The Bots list's Hidden section (desktop `hiddenSection`): the bots hidden from the list, dimmed under a heading at the
/// bottom of each computer's group (with Group by computer off, once for the whole list), folded until unfolded on
/// this device. Never a section the user made: one may be named "Hidden" too.
public enum HiddenRoster {
    /// The `@AppStorage` key of the scopes (a computer's id, or `MergedRoster.scope`) whose Hidden section is unfolded,
    /// one per line: folded is the default.
    public static let storageKey = "openHiddenSections"

    /// `stores`' hidden bots (`BotStore.hiddenBots`: never the plain box), by name.
    @MainActor public static func items(_ stores: [BotStore], accountId: String?) -> [RosterItem] {
        stores.flatMap { store in
            store.hiddenBots.map {
                RosterItem(ref: BotReference(accountId: accountId, computerId: store.computer.id, botId: $0.id), bot: $0, computer: store.computer)
            }
        }
        .sorted { $0.bot.name.localizedStandardCompare($1.bot.name) == .orderedAscending }
    }

    public static func isOpen(_ scope: ComputerID, stored: String) -> Bool { opened(stored).contains(scope) }

    /// `stored` with `scope` unfolded if it was folded, folded if it was unfolded.
    public static func toggled(_ scope: ComputerID, stored: String) -> String {
        var scopes = opened(stored)
        if scopes.remove(scope) == nil { scopes.insert(scope) }
        return scopes.sorted().joined(separator: "\n")
    }

    private static func opened(_ stored: String) -> Set<ComputerID> { Set(stored.split(separator: "\n").map(String.init)) }
}
