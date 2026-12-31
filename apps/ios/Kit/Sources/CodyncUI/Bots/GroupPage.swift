import CodyncKit
import SwiftUI

/// A group's page, where it is changed or only read: its members' faces over the system's groups of rows, in the look
/// of the Usage screen's.
struct GroupPage<Groups: View>: View {
    let faces: [Bot]
    @ViewBuilder let groups: Groups
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        List {
            Section {
                GroupAvatar(members: faces, size: 84)
                    .frame(maxWidth: .infinity)
                    .listRowInsets(EdgeInsets())
                    .listRowBackground(Color.clear)
            }
            groups.listRowBackground(Palette.surface)
        }
        .listStyle(.insetGrouped)
        .buttonStyle(RowPress())
        .scrollContentBackground(.hidden)
        .scrollIndicators(.hidden)
        .contentMargins(.top, Space.s8, for: .scrollContent)
        // A computer's name over its bots is a row lower than the others.
        .environment(\.defaultMinListRowHeight, 0)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: faces.map(\.id))
        .background(Palette.background)
    }
}

/// A row that is a button, darker while it is pressed: the system shows a press only on the ground it draws itself.
private struct RowPress: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        // Past the row's insets; the row cuts what goes over its own edges.
        let row = Rectangle().inset(by: -Space.s20)
        configuration.label
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(configuration.isPressed ? Palette.fieldStrong : .clear, in: row)
            .contentShape(row)
    }
}
