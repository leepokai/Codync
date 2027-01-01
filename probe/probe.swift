import SwiftUI
import UIKit

// One file, one question: four sheets over a page, a secure field typed in on the top one. Its form is switched off while it
// saves, which takes the keyboard down. In which pages behind do the sheets' contents start over as that happens?

enum Way: String, CaseIterable {
    /// Nothing is measured.
    case plain
    /// The page is in a GeometryReader and hands the keyboard's height down in the environment (what the app does).
    case readerRoom
    /// In a GeometryReader, which hands down nothing.
    case readerOnly
    /// Measured beside the page, handed down in the environment afterwards.
    case measuredRoom
    /// As readerRoom, with the sheets' presenters outside of it.
    case sheetsOutside
    /// As readerRoom, and the presenters take the environment there was outside the reader.
    case outerEnvironment
    /// As readerRoom, and the form lets go of its field before it is switched off.
    case resignsFirst
    /// As readerRoom, and only the room is pinned for the presenter.
    case roomPinned
}

extension EnvironmentValues {
    @Entry var room: CGFloat = 0
    @Entry var outer: EnvironmentValues?
    @Entry var way = Way.plain
}

@MainActor enum Born {
    static var next = 0
    static var seen: [Int: [Int]] = [:]
    static let start = Date()
    static func say(_ text: String) { print("PROBE \(String(format: "%7.3f", Date().timeIntervalSince(start))) \(text)") }
}

@MainActor final class Birth {
    let id: Int
    init() { Born.next += 1; id = Born.next }
}

@main struct Probe: App {
    var body: some Scene { WindowGroup { Root() } }
}

private struct Root: View {
    @State private var way: Way?

    var body: some View {
        ZStack {
            Color.white
            if let way { Behind(way: way).environment(\.way, way).id(way) }
        }
        .task {
            for round in 1...2 {
                for next in Way.allCases {
                    Born.seen = [:]
                    Born.say("== \(round) \(next.rawValue)")
                    way = next
                    try? await Task.sleep(for: .seconds(11))
                    let twice = Born.seen.filter { Set($0.value).count > 1 }.keys.sorted()
                    print("PROBE RESULT \(round) \(next.rawValue): \(twice.isEmpty ? "kept" : "started over at \(twice)") \(Born.seen.sorted { $0.key < $1.key }.map { "\($0.key):\($0.value)" })")
                    way = nil
                    UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first?.rootViewController?.dismiss(animated: false)
                    try? await Task.sleep(for: .seconds(2))
                }
            }
            print("PROBE done")
        }
    }
}

private struct Behind: View {
    let way: Way
    @State private var open = false
    @State private var covered: CGFloat = 0
    @Environment(\.self) private var outer

    var body: some View {
        page.task { try? await Task.sleep(for: .seconds(0.3)); open = true }
    }

    @ViewBuilder private var page: some View {
        switch way {
        case .plain:
            words.sheets(1, isPresented: $open)
        case .readerRoom, .resignsFirst, .roomPinned:
            GeometryReader { page in
                words.sheets(1, isPresented: $open)
                    .environment(\.room, page.safeAreaInsets.bottom)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        case .outerEnvironment:
            GeometryReader { page in
                words.sheets(1, isPresented: $open)
                    .environment(\.room, page.safeAreaInsets.bottom)
                    .environment(\.outer, outer)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        case .readerOnly:
            GeometryReader { _ in words.sheets(1, isPresented: $open).frame(maxWidth: .infinity, maxHeight: .infinity) }
        case .measuredRoom:
            words.sheets(1, isPresented: $open)
                .environment(\.room, covered)
                .background { Color.clear.onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { covered = $0 } }
        case .sheetsOutside:
            GeometryReader { page in
                words.environment(\.room, page.safeAreaInsets.bottom).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .sheets(1, isPresented: $open)
        }
    }

    private var words: some View { Words() }
}

private struct Words: View {
    @Environment(\.room) private var room
    var body: some View {
        VStack { Spacer(); Text("Behind"); Color.gray.opacity(0.3).frame(height: 40 + (room > 100 ? 0 : 60)) }
    }
}

private extension View {
    /// The app's way: the presenter stands behind, and runs again only when what it presents opens or closes.
    func sheets(_ depth: Int, isPresented: Binding<Bool>) -> some View {
        background { Presenter(depth: depth, shown: isPresented.wrappedValue, isPresented: isPresented).equatable() }
    }
}

private struct Presenter: View, Equatable {
    let depth: Int
    let shown: Bool
    @Binding var isPresented: Bool
    @Environment(\.way) private var way
    @Environment(\.outer) private var outer

    nonisolated static func == (a: Self, b: Self) -> Bool { a.shown == b.shown }

    var body: some View {
        switch way {
        case .outerEnvironment where outer != nil:
            sheet.environment(\.self, outer ?? EnvironmentValues())
        case .roomPinned:
            sheet.environment(\.room, 0)
        default:
            sheet
        }
    }

    private var sheet: some View { Color.clear.sheet(isPresented: $isPresented) { Level(depth: depth).environment(\.way, way) } }
}

private struct Level: View {
    let depth: Int
    @State private var birth = Birth()
    @State private var open = false

    var body: some View {
        NavigationStack {
            Group { if depth == 4 { Keys() } else { Text("Level \(depth)") } }
                .navigationTitle("Level \(depth)")
        }
        .sheets(depth + 1, isPresented: $open)
        .onAppear { Born.seen[depth, default: []].append(birth.id); Born.say("level \(depth) \(birth.id) comes") }
        .onDisappear { Born.say("level \(depth) \(birth.id) goes") }
        .task {
            // One that started over opens nothing: its new self has nothing open.
            guard depth < 4, Born.seen[depth]?.count == 1 else { return }
            try? await Task.sleep(for: .seconds(0.9))
            open = true
        }
    }
}

private struct Keys: View {
    @State private var text = ""
    @State private var busy = false
    @State private var birth = Birth()
    @FocusState private var focused: Bool
    @Environment(\.way) private var way

    var body: some View {
        Form {
            SecureField("Value", text: $text).focused($focused)
        }
        .disabled(busy)
        .toolbar { if busy { ProgressView() } }
        .onAppear { Born.seen[5, default: []].append(birth.id) }
        .task {
            guard Born.seen[5]?.count == 1 else { return }
            try? await Task.sleep(for: .seconds(0.9))
            focused = true
            try? await Task.sleep(for: .seconds(1.5))
            text = "made-up"
            try? await Task.sleep(for: .seconds(0.5))
            let up = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first?.keyboardLayoutGuide.layoutFrame.height ?? -1
            Born.say("saves, keyboard \(up)")
            if way == .resignsFirst {
                UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
            }
            busy = true
        }
    }
}
