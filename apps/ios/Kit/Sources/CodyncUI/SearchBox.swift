import CodyncKit
import SwiftUI

/// A page's search on glass at its bottom, where a chat has its message box. The button at its end leaves the search.
public struct SearchBox: View {
    @Binding private var text: String
    private let typing: FocusState<Bool>.Binding
    private let close: () -> Void

    public init(text: Binding<String>, typing: FocusState<Bool>.Binding, close: @escaping () -> Void) {
        _text = text
        self.typing = typing
        self.close = close
    }

    public var body: some View {
        let open = typing.wrappedValue || !text.isEmpty
        HStack(spacing: Space.s12) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.secondary).accessibilityHidden(true)
            TextField(L10n.tr("Search"), text: $text).textFieldStyle(.plain).plainTextInput().submitLabel(.search).focused(typing)
            if open { IconButton("Close search", systemImage: "xmark", size: 34, action: close).transition(.opacity) }
        }
        .padding(.leading, Space.s16)
        .padding(.trailing, Space.s6)
        .frame(minHeight: 48)
        .contentShape(Capsule())
        .onTapGesture { typing.wrappedValue = true }
        .glass(in: Capsule())
        .animation(Motion.fade, value: open)
        .padding(.horizontal, Space.s16)
        .padding(.bottom, Space.s8)
    }
}
