import CodyncKit
import SwiftUI
import UIKit

struct BrowserStrip: View {
    let botId: String
    @Environment(BotStore.self) private var model
    @State private var watching = false

    var body: some View {
        if let tab = model.hello?.browser?.open?.first(where: { $0.botId == botId }), let client = model.client {
            Button { watching = true } label: {
                Label((tab.site ?? L10n.tr("Browser")) + (tab.asks ? " · " + L10n.tr("Needs you") : ""), systemImage: "globe")
                    .font(.footnote).lineLimit(1)
            }
            .sheet(isPresented: $watching) { BrowserView(botId: botId, client: client).id(botId) }
        }
    }
}

private struct Frame: Decodable, Sendable {
    struct Picture: Decodable { var jpeg: String }
    struct Dialog: Decodable { var text: String }
    var open: Bool
    var number: UInt64?
    var control: String?
    var picture: Picture?
    var url: String?
    var dialog: Dialog?
}

private struct BrowserInput: Encodable, Sendable {
    var type: String
    var phase: String?
    var x: Double?
    var y: Double?
    var dx: Double?
    var dy: Double?
    var text: String?
    var key: String?
    var accept: Bool?
}

private struct BrowserView: View {
    struct Request: Encodable {
        var botId: String
        var after: UInt64?
        var take: Bool?
        var inputs: [BrowserInput]?
    }

    let botId: String
    let client: HostClient
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @State private var frame: Frame?
    @State private var image: UIImage?
    @State private var text = ""
    @State private var failed = false
    @State private var busy = false
    @State private var generation = 0
    private var mine: Bool { frame?.control == "user" && !failed && !busy }

    var body: some View {
        NavigationStack {
            VStack(spacing: Space.s12) {
                Text(frame?.url ?? "").font(.caption).lineLimit(2)
                if failed {
                    Button(L10n.tr("Try again")) { failed = false; generation += 1 }
                } else if let image, phase == .active {
                    Image(uiImage: image).resizable().scaledToFit()
                        .overlay { GeometryReader { box in
                            Color.clear.contentShape(Rectangle()).gesture(DragGesture(minimumDistance: 0).onEnded { drag in
                                let x = drag.startLocation.x / box.size.width
                                let y = drag.startLocation.y / box.size.height
                                if abs(drag.translation.height) > 5 || abs(drag.translation.width) > 5 {
                                    input([.init(type: "scroll", x: x, y: y, dx: -drag.translation.width, dy: -drag.translation.height)])
                                } else {
                                    input(["down", "up"].map { .init(type: "pointer", phase: $0, x: x, y: y) })
                                }
                            })
                        } }
                } else { ProgressView() }
                if mine {
                    if let dialog = frame?.dialog { Text(dialog.text).lineLimit(4) }
                    HStack {
                        SecureField(L10n.tr("Text"), text: $text).onSubmit(send)
                        Button(L10n.tr("Send"), action: send)
                        if frame?.dialog != nil {
                            Button(L10n.tr("Cancel")) { text = ""; input([.init(type: "dialog", accept: false)]) }
                        } else {
                            ForEach(["Tab", "Backspace", "Enter"], id: \.self) { key in
                                Button(L10n.tr(key)) { input([.init(type: "key", key: key)]) }
                            }
                        }
                    }.font(.footnote)
                }
                Button(L10n.tr(mine ? "Hand back to bots" : "Take over")) {
                    request("browserControl", Request(botId: botId, take: !mine))
                }.disabled(frame == nil || busy || failed || frame?.control == "elsewhere")
                Button(L10n.tr("Stop"), role: .destructive) {
                    request("browserStop", Request(botId: botId))
                }.disabled(busy)
            }
            .padding().navigationTitle(L10n.tr("Browser")).navigationBarTitleDisplayMode(.inline)
            .toolbar { Button(L10n.tr("Close")) { dismiss() } }
        }
        .onChange(of: mine) { text = "" }
        .task(id: generation) { await watch() }
        .onChange(of: phase) { text = ""; image = nil; generation += 1 }
    }

    private func watch() async {
        guard phase == .active else { return }
        var after: UInt64 = 0
        do {
            while !Task.isCancelled {
                let next: Frame = try await client.call("browserFrame", Request(botId: botId, after: after))
                guard !Task.isCancelled else { return }
                guard next.open else { dismiss(); return }
                after = next.number ?? 0
                frame = next
                if let jpeg = next.picture?.jpeg, let data = Data(base64Encoded: jpeg) { image = UIImage(data: data) }
            }
        } catch { if !Task.isCancelled { failed = true } }
    }

    private func send() {
        input([frame?.dialog == nil ? .init(type: "text", text: text) : .init(type: "dialog", text: text, accept: true)])
        text = ""
    }

    private func input(_ inputs: [BrowserInput]) {
        guard mine else { return }
        request("browserInput", Request(botId: botId, inputs: inputs))
    }

    private func request(_ method: String, _ args: Request) {
        let change = args.inputs == nil
        if change { busy = true }
        Task {
            defer { if change { busy = false } }
            do {
                let _: Empty = try await client.call(method, args)
                if method == "browserStop" { dismiss() }
                else if change { frame = nil; generation += 1 }
            } catch { failed = true }
        }
    }
}
