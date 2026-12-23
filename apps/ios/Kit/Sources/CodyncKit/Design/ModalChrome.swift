import SwiftUI

// The modal chrome shared by the app and its extensions: icon buttons, a modal's title row, and closing it.
// The app presents modals with `.codyncSheet` (CodyncUI), which puts them in a `NavigationStack`; a share extension's
// sheet is the system's own, with its own stack.

// MARK: - Icon button

/// Plain icon button that lights up on hover and press. Icon-only, labelled for VoiceOver.
/// In a system bar (a `ModalHeader`'s actions) it is the system's own glass button instead.
public struct IconButton: View {
    let title: String
    let systemImage: String
    let size: CGFloat
    let action: () -> Void
    @Environment(\.inSystemBar) private var inSystemBar

    public init(_ title: String, systemImage: String, size: CGFloat = 36, action: @escaping () -> Void) {
        self.title = title
        self.systemImage = systemImage
        self.size = size
        self.action = action
    }

    public var body: some View {
        let button = Button(L10n.tr(title), systemImage: systemImage, action: action)
            .labelStyle(.iconOnly)
            .help(L10n.tr(title))
        if inSystemBar { button } else { button.buttonStyle(IconButtonStyle(size: size)) }
    }
}

public struct IconButtonStyle: ButtonStyle {
    private let size: CGFloat

    public init(size: CGFloat = 36) {
        self.size = size
    }

    public func makeBody(configuration: Configuration) -> some View {
        IconButtonBody(configuration: configuration, size: size)
    }

    private struct IconButtonBody: View {
        let configuration: Configuration
        let size: CGFloat
        @State private var hovering = false
        @Environment(\.isEnabled) private var isEnabled

        var body: some View {
            configuration.label
                .font(.system(size: size / 2, weight: .medium))
                .foregroundStyle(hovering ? Palette.text : Palette.secondary)
                .frame(width: size, height: size)
                .background(
                    configuration.isPressed ? Palette.fieldStrong : hovering ? Palette.field : .clear,
                    in: RoundedRectangle(cornerRadius: Radius.s, style: .continuous)
                )
                .opacity(isEnabled ? 1 : 0.35)
                .scaleEffect(configuration.isPressed ? Motion.pressScale : 1)
                .animation(Motion.press, value: configuration.isPressed)
                .animation(Motion.hover, value: hovering)
                .contentShape(Rectangle())
                .onHover { hovering = $0 }
        }
    }
}

// MARK: - Modal header

/// A modal's title and corner buttons, in the system bar of the stack the modal is in: the system Close (`role: .close`)
/// at the leading corner, the title in the middle, the optional actions as the system's glass buttons at the trailing one.
/// Takes no room of its own: the content starts under the bar.
public struct ModalHeader<Title: View, Trailing: View>: View {
    let title: Title
    let trailing: Trailing
    @Environment(\.dismissModal) private var dismiss

    /// A header whose title is a view (a bot pair, say), set in the header's font.
    public init(@ViewBuilder title: () -> Title, @ViewBuilder trailing: () -> Trailing) {
        self.title = title()
        self.trailing = trailing()
    }

    public var body: some View {
        Color.clear
            .frame(height: 0)
            .toolbar {
                ModalCloseItem { dismiss() }
                ToolbarItem(placement: .principal) {
                    title
                        .font(.body.weight(.semibold))
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                        .accessibilityAddTraits(.isHeader)
                }
                if Trailing.self != EmptyView.self {
                    ToolbarItemGroup(placement: .topBarTrailing) {
                        trailing.environment(\.inSystemBar, true)
                    }
                }
            }
            .navigationBarTitleDisplayMode(.inline)
            .showsSystemBar()
    }
}

/// The system Close (`role: .close`) at a sheet's leading corner; Esc closes too.
public struct ModalCloseItem: ToolbarContent {
    let label: String
    let action: () -> Void

    public init(_ label: String = "Close", action: @escaping () -> Void) {
        self.label = label
        self.action = action
    }

    public var body: some ToolbarContent {
        ToolbarItem(placement: .cancellationAction) {
            Button(role: .close, action: action)
                .accessibilityLabel(L10n.tr(label))
                .keyboardShortcut(.cancelAction)
        }
    }
}

/// Whether a sheet's content puts anything in its stack's system bar; with nothing there the bar is hidden,
/// so it takes no room.
public struct ShowsSystemBar: PreferenceKey {
    public static let defaultValue = false
    public static func reduce(value: inout Bool, nextValue: () -> Bool) { value = value || nextValue() }
}

public extension View {
    /// Says this sheet's content uses its stack's system bar (a `ModalHeader`, or a `.toolbar` of its own).
    func showsSystemBar() -> some View { preference(key: ShowsSystemBar.self, value: true) }
}

public extension ModalHeader where Title == Text {
    init(_ title: String, @ViewBuilder trailing: () -> Trailing) {
        self.init(title: { Text(L10n.tr(title)) }, trailing: trailing)
    }
}

public extension ModalHeader where Title == Text, Trailing == EmptyView {
    init(_ title: String) { self.init(title) { EmptyView() } }
}

public extension ModalHeader where Trailing == EmptyView {
    init(@ViewBuilder title: () -> Title) { self.init(title: title) { EmptyView() } }
}

/// Closes the modal the view is in (the replacement for `\.dismiss` inside `.codyncSheet`).
public struct DismissModalAction: Sendable {
    let action: @MainActor @Sendable () -> Void

    public init(_ action: @escaping @MainActor @Sendable () -> Void) { self.action = action }

    @MainActor public func callAsFunction() { action() }
}

public extension EnvironmentValues {
    @Entry var dismissModal = DismissModalAction {}
    /// Set on what sits in a system bar, where buttons take the system's look.
    @Entry var inSystemBar = false
}
