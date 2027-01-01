import SwiftUI

public extension EnvironmentValues {
    /// Something else is in front of the page this is in: another tab, or, over the drawer's list, the page beside it. What it had
    /// open over the screen goes, or the page a link leads to opens under that.
    @Entry var standsBehind = false
}

extension View {
    /// Closes what `isPresented` opened over the screen once its page `standsBehind`.
    func closesBehind(_ isPresented: Binding<Bool>) -> some View { modifier(ClosesBehind(isPresented: isPresented)) }
}

private struct ClosesBehind: ViewModifier {
    @Binding var isPresented: Bool
    @Environment(\.standsBehind) private var standsBehind

    func body(content: Content) -> some View {
        if Trial.without("closes") {
            content
        } else {
            content.onChange(of: standsBehind) { if standsBehind, isPresented { isPresented = false } }
        }
    }
}
