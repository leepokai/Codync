import CodyncKit
import SwiftUI

/// A model panel's bottom row (the desktop's footer): when the chat is summarized in the middle (`CompactionPicker`)
/// and the permissions at the right end (`ModeMenu`), each where this place can change it; a plan thread's permissions
/// read Read only, not a choice. Only the permissions' label gives way on a narrow screen. While a fallback runs they
/// are the bot's own settings, shown as they are (`locked`), with where they change under them.
struct PanelMenus: View {
    var compaction: Binding<CompactionThreshold>?
    /// The saved bot: its window's sizes, the size its agent compacts at by the user's settings, and its cache switches.
    var bot: Bot?
    /// The bot's own settings, where this place changes its cache switches (`CacheSwitch`) in the summarizing menu.
    var botSettings: Binding<BotDraft>?
    var mode: Binding<String?>?
    /// A plan thread's: Read only in the menu's place.
    var readOnly = false
    /// The agent's model list; nil while it loads.
    let catalog: AgentModels?
    /// What the agent calls `mode`, where its list may lack it.
    var modeName: String?
    /// Shown, not chosen here (a fallback runs): where they change.
    var locked: String?

    var body: some View {
        if summarizes || mode != nil || readOnly {
            VStack(alignment: .leading, spacing: Space.s4) {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: Space.s8) {
                        Spacer(minLength: 0)
                        if summarizes {
                            summarizing
                            Spacer(minLength: 0)
                        }
                        permissions
                    }
                    VStack(alignment: .trailing, spacing: 0) {
                        summarizing
                        permissions
                    }
                    .frame(maxWidth: .infinity, alignment: .trailing)
                }
                if let locked { Text(L10n.tr(locked)).font(.caption).foregroundStyle(Palette.secondary) }
            }
        }
    }

    private var summarizes: Bool { compaction != nil || switches }

    @ViewBuilder private var summarizing: some View {
        if locked == nil, summarizes {
            CompactionPicker(selection: compaction, range: bot?.compactionTokens, own: bot?.agentCompactSize, settings: botSettings, bot: bot)
        } else if let compaction {
            CompactionValue(selection: compaction.wrappedValue, own: bot?.agentCompactSize)
        }
    }

    @ViewBuilder private var permissions: some View {
        if readOnly {
            Label(L10n.tr("Read only"), systemImage: "lock")
                .font(.subheadline)
                .foregroundStyle(Palette.secondary)
                .frame(minHeight: 32)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(L10n.tr("Permissions"))
                .accessibilityValue(L10n.tr("Read only"))
                .accessibilityIdentifier("plan-permissions")
        } else if let mode {
            if locked == nil { ModeMenu(mode: mode, catalog: catalog, name: modeName) } else { ModeValue(mode: mode.wrappedValue, catalog: catalog, name: modeName) }
        }
    }

    /// Whether the bot has cache switches this place changes: the summarizing menu shows for them alone too. Not while a
    /// fallback runs (`locked`): they're the bot's own settings, changed in Settings.
    private var switches: Bool { Self.showsSwitches(locked: locked, botSettings: botSettings, bot: bot) }

    static func showsSwitches(locked: String?, botSettings: Binding<BotDraft>?, bot: Bot?) -> Bool {
        guard locked == nil, let botSettings, let bot else { return false }
        return !botSettings.wrappedValue.cacheSwitches(of: bot).isEmpty
    }
}
