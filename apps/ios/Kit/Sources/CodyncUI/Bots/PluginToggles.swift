import CodyncKit
import SwiftUI

extension EnvironmentValues {
    /// How many lines an installed connector's or skill's note takes; the details sheet keeps long ones to two.
    @Entry var pluginNoteLines: Int?
}

/// A card of on/off switches for the connectors or skills installed on the computer.
struct PluginToggles: View {
    let title: String
    let empty: String
    let items: [(id: String, name: String, detail: String)]
    @Binding var selection: [String]
    /// Shows an item's details from an info button beside its switch.
    var info: ((_ id: String) -> Void)?
    @Environment(\.pluginNoteLines) private var noteLines

    var body: some View {
        CardSection(title) {
            if items.isEmpty {
                Text(L10n.tr(empty)).foregroundStyle(Palette.secondary)
            }
            ForEach(items, id: \.id) { item in
                HStack(spacing: Space.s4) {
                    SwitchRow(item.name, detail: item.detail.isEmpty ? nil : item.detail, detailLines: noteLines, isOn: Binding(
                        get: { selection.contains(item.id) },
                        set: { on in
                            selection.removeAll { $0 == item.id }
                            if on { selection.append(item.id) }
                        }
                    ))
                    if let info {
                        IconButton("About \(item.name)", systemImage: "info.circle") { info(item.id) }
                    }
                }
            }
        }
    }
}
