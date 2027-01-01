import CodyncKit
import SwiftUI

/// A group's page, where it is made, changed or only read: its members' faces over the system's groups of rows, in the look
/// of the Usage screen's.
struct GroupPage<Groups: View>: View {
    let faces: [Bot]
    /// Why it couldn't be saved, over the page, where it is seen however far down that is.
    var error: String?
    @ViewBuilder let groups: Groups
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(spacing: 0) {
            if let error {
                Text(L10n.tr(error))
                    .font(.footnote)
                    .foregroundStyle(Palette.danger)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, Space.s20)
                    .padding(.vertical, Space.s8)
                    .transition(.opacity)
            }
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
            .scrollDismissesKeyboard(.interactively)
            .contentMargins(.top, Space.s8, for: .scrollContent)
            // A computer's name over its bots is a row lower than the others.
            .environment(\.defaultMinListRowHeight, 0)
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: faces.map(\.id))
        }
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

/// A group's name, whole however long: the field wraps, but what it holds is one line, and Return ends the typing.
struct GroupNameField: View {
    @Binding var name: String
    let prompt: String
    @FocusState private var typing: Bool

    var body: some View {
        TextField(prompt, text: $name, axis: .vertical)
            .foregroundStyle(Palette.text)
            .submitLabel(.done)
            .focused($typing)
            .onChange(of: name) { old, new in
                let line = OneLine.edited(old, to: new)
                guard line != new else { return }
                // After the edit's own update: a field in a list's row doesn't show what the name becomes within it.
                Task {
                    name = line ?? old
                    if line == nil { typing = false }
                }
            }
    }
}

/// The bots a group has or can take in, over how they answer.
struct MembersSection<Rows: View>: View {
    /// What there is to say of the ones picked.
    var note: String?
    @ViewBuilder let rows: Rows

    var body: some View {
        Section {
            rows
        } header: {
            SectionHeading("Members")
        } footer: {
            VStack(alignment: .leading, spacing: Space.s8) {
                if let note { Text(note) }
                Text(L10n.tr("The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up."))
            }
            .font(.caption)
            .foregroundStyle(Palette.secondary)
        }
        .listRowInsets(.vertical, Space.s10)
    }
}
