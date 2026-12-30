import CodyncKit
import SwiftUI

/// The bar over the drawer's list: who is signed in, the list's title over a line about it, and its buttons on one glass;
/// while searching, the search box in their place. Ours, since the system's bar drops the title in this width, or folds
/// Search and New into a menu.
public struct DrawerHeader<Account: View, Buttons: View>: View {
    private let title: String
    private let line: String
    private let prompt: String
    @Binding private var search: String?
    private let account: Account
    private let buttons: Buttons
    @FocusState private var typing: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// `search`: what is searched for, nil while the box is closed.
    public init(_ title: String, line: String, search: Binding<String?>, prompt: String,
                @ViewBuilder account: () -> Account, @ViewBuilder buttons: () -> Buttons) {
        self.title = title
        self.line = line
        self.prompt = prompt
        _search = search
        self.account = account()
        self.buttons = buttons()
    }

    public var body: some View {
        ZStack {
            if search == nil { bar } else { box }
        }
        .frame(minHeight: 48)
        .padding(.leading, Space.s16)
        .padding(.trailing, Space.s12)
        .padding(.bottom, Space.s8)
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: search == nil)
    }

    private var bar: some View {
        HStack(spacing: Space.s8) {
            account
                .buttonStyle(.plain)
                .padding(.horizontal, Space.s10)
                .frame(minHeight: 44)
                .glass(in: Capsule(), as: .button)
            // It has its room before the buttons spread out.
            ListTitle(title: L10n.tr(title), line: .words(line)).padding(.leading, Space.s4).layoutPriority(1)
            HStack(spacing: 0) { buttons }
                .labelStyle(BarMark())
                .buttonStyle(.plain)
                .font(.body.weight(.medium))
                .foregroundStyle(Palette.text)
                .frame(minWidth: 132, maxWidth: 157)
                .glass(in: Capsule())
                // Else a lone button among menus takes the whole glass for its place, and a tap on it by its name lands on
                // the first menu.
                .accessibilityElement(children: .contain)
                .frame(maxWidth: .infinity, alignment: .trailing)
        }
        // As far as the system's own bars grow.
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .transition(.opacity)
    }

    private var box: some View {
        SearchBox(prompt, text: Binding(get: { search ?? "" }, set: { search = $0 }), typing: $typing) { search = nil }
            .onAppear { typing = true }
            .transition(.opacity)
    }
}

/// A button's symbol alone, over its whole place in the bar.
private struct BarMark: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        Label(configuration).labelStyle(.iconOnly).frame(maxWidth: .infinity, minHeight: 44).contentShape(Rectangle())
    }
}

/// Opens the drawer, at the leading end of a tab's first page. `dot`: the highest of what the drawer lists beside what the
/// tab shows.
public struct DrawerButton: View {
    private let title: String
    private let dot: NotificationDot?
    private let open: () -> Void

    public init(_ title: String, dot: NotificationDot?, open: @escaping () -> Void) {
        self.title = title
        self.dot = dot
        self.open = open
    }

    public var body: some View {
        Button(action: open) {
            MenuMark()
                .stroke(Palette.text, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                .frame(width: 22, height: 22)
                .overlay(alignment: .topTrailing) {
                    if let dot { NotificationDotView(dot, size: 9).offset(x: Space.s2).transition(.opacity) }
                }
                .animation(Motion.fade, value: dot)
        }
        .accessibilityLabel(L10n.tr(title))
        .accessibilityValue(dot.map { L10n.tr($0.label) } ?? "")
        .accessibilityIdentifier("open-drawer")
    }
}

/// Two lines, the lower one shorter.
private struct MenuMark: Shape {
    func path(in rect: CGRect) -> Path {
        Path { path in
            for (y, end) in [(0.34, 0.89), (0.66, 0.57)] {
                path.move(to: CGPoint(x: rect.width * 0.11, y: rect.height * y))
                path.addLine(to: CGPoint(x: rect.width * end, y: rect.height * y))
            }
        }
    }
}
