import CodyncKit
import SwiftUI

/// A search on glass: at the bottom of a page, where a chat has its message box, and in the drawer's bar. The button at its
/// end leaves the search.
public struct SearchBox: View {
    private let prompt: String
    @Binding private var text: String
    private let typing: FocusState<Bool>.Binding
    private let close: () -> Void

    public init(_ prompt: String = "Search", text: Binding<String>, typing: FocusState<Bool>.Binding, close: @escaping () -> Void) {
        self.prompt = prompt
        _text = text
        self.typing = typing
        self.close = close
    }

    public var body: some View {
        let open = typing.wrappedValue || !text.isEmpty
        HStack(spacing: Space.s12) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.secondary).accessibilityHidden(true)
            TextField(L10n.tr(prompt), text: $text).textFieldStyle(.plain).plainTextInput().submitLabel(.search).focused(typing)
            if open { IconButton("Close search", systemImage: "xmark", size: 34, action: close).transition(.opacity) }
        }
        .padding(.leading, Space.s16)
        .padding(.trailing, Space.s6)
        .frame(minHeight: 48)
        .contentShape(Capsule())
        .onTapGesture { typing.wrappedValue = true }
        .glass(in: Capsule())
        .animation(Motion.fade, value: open)
    }
}
