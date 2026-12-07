import CodyncKit
import SwiftUI

/// A device preference: while the computer's bots run more than one agent, the roster marks each bot with its
/// agent's logo. On by default.
public enum AgentLogos {
    public static let storageKey = "showAgentLogos"
}

/// How a bot's agent picture sits on the roster. `icon` keeps the chosen icon large and the agent's logo in the
/// corner; `original` shows only that picture.
public enum AgentPortraits {
    public static let storageKey = "agentPortrait"
    public static let original = "original"
    public static let icon = "icon"
}

/// The agent's logo on a background-colored disc, for an avatar's bottom-left corner.
struct AgentBadge: View {
    let registry: String
    let size: CGFloat

    var body: some View {
        AgentIcon(registry: registry, size: size * 0.7)
            .frame(width: size, height: size)
            .background(Palette.background, in: Circle())
    }
}

/// Settings › Appearance: whether the roster shows agent logos on this device.
public struct AgentLogosToggle: View {
    @AppStorage(AgentLogos.storageKey) private var on = true

    public init() {}

    public var body: some View {
        SwitchRow("Show agent logos", detail: "Marks each bot with its agent's logo when your bots use more than one agent.", isOn: $on)
    }
}

/// The agents of a group's members, in the same cluster as their characters (`GroupAvatar`).
struct GroupAgentFaces: View {
    let registries: [String]
    let size: CGFloat

    var body: some View {
        ZStack {
            switch registries.count {
            case 0:
                Image(systemName: "person.2").font(.system(size: size * 0.4)).foregroundStyle(.secondary)
            case 1:
                AgentIcon(registry: registries[0], size: size)
            case 2:
                place(registries[1], size * 0.66, .topTrailing)
                place(registries[0], size * 0.66, .bottomLeading)
            case 3:
                place(registries[0], size * 0.55, .top)
                place(registries[1], size * 0.55, .bottomLeading)
                place(registries[2], size * 0.55, .bottomTrailing)
            default:
                place(registries[0], size * 0.5, .topLeading)
                place(registries[1], size * 0.5, .topTrailing)
                place(registries[2], size * 0.5, .bottomLeading)
                if registries.count == 4 {
                    place(registries[3], size * 0.5, .bottomTrailing)
                } else {
                    Text(L10n.tr("+\(registries.count - 3)"))
                        .font(.system(size: size * 0.24, weight: .bold, design: .rounded))
                        .foregroundStyle(.secondary)
                        .frame(width: size * 0.5, height: size * 0.5)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                }
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    private func place(_ registry: String, _ side: CGFloat, _ corner: Alignment) -> some View {
        AgentIcon(registry: registry, size: side)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: corner)
    }
}

/// Settings › Appearance: each bot's agent picture, or the chosen icon large with the logo in the corner.
public struct AgentPortraitPicker: View {
    @AppStorage(AgentPortraits.storageKey) private var style = AgentPortraits.icon

    public init() {}

    public var body: some View {
        ValueRow("Agent portrait", detail: "Show each bot's agent picture, or keep your icon large with the agent's logo in the corner.") {
            ChoicePicker(selection: $style, options: [
                (id: AgentPortraits.original, label: "Original picture"),
                (id: AgentPortraits.icon, label: "Icon with badge"),
            ])
        }
    }
}
