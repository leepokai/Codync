// Breaks every rule of apps/ios/.swiftlint.yml once, and holds look-alikes the rules must leave alone. Never built:
// run.mjs has SwiftLint find these mistakes with every check of the app, so a rule it doesn't apply can't pass for kept.
// A new rule needs its line here.
import Combine
import SwiftUI

struct Samples: View {
    @State private var shown = false

    var body: some View {
        Menu { Text("bare_menu") } label: { Text("Open") }
        ContextMenu { Text("Not a Menu { of the system's") } // Picker("Model", selection: $model)
        Text("system_sheet").sheet(isPresented: $shown) { Text("Hi") }
        Text("Ours").codyncSheet(isPresented: $shown) { Text("Hi") }
        Text("system_dialog").alert("Stop?", isPresented: $shown) {}
        IconButton("Close", systemImage: "xmark") { shown = false }
        ProgressView()
        Circle().animation(.linear(duration: 1).repeatForever(autoreverses: false), value: shown)
        Circle().animation(.linear(duration: 1).repeatForever(autoreverses: true), value: shown)
        ScrollView {}.refreshable { await load() }
        ContentUnavailableView("Nothing here", systemImage: "tray")
        Toggle("On", isOn: $shown).toggleStyle(.switch)
        Text("system_navigation_bar").navigationTitle("Bots")
        Text("page_under_the_tabs").navigationDestination(isPresented: $shown) { Text("Hi") }
        Text("Ours").navigationDestination(isPresented: $shown) { Text("Hi").overTabRow() }
        GeometryReader { page in Text("keyboard_in_environment").environment(\.room, max(0, 72 - page.safeAreaInsets.bottom)) }
        Text("Ours").environment(\.tabRowTop, 72) // and no keyboard
        List { Text("system_list") }
        BotList { Text("Not a List { of the system's") }
    }
}

let wheel = UIActivityIndicatorView()
let above = UIWindow(frame: .zero)
func shown(in window: UIWindow) {}
final class Box: @unchecked Sendable {}

func fill() async throws {
    chat?.title = try await client.title()
    self?.title = try await client.title()
    let title = try await client.title() // never `chat?.title = try await client.title()`
    chat?.title = title
}

let first = try! read() // swiftlint:disable:this force_try
// The file ships with the app.
let second = try! read() // swiftlint:disable:this force_try
