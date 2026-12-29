import CoreGraphics
import Foundation

/// What the user does in a bot's browser (`browserInput`). Places are parts of the picture, from 0 to 1.
public enum BrowserInput: Encodable, Equatable, Sendable {
    public enum Phase: String, Encodable, Sendable { case down, drag, up }

    case pointer(Phase, at: CGPoint, button: String, count: Int)
    case scroll(at: CGPoint, by: CGVector)
    case text(String)
    case key(String, shift: Bool)
    case selectAll, back, forward, reload
    case go(String)
    case dialog(accept: Bool, text: String?)

    private enum Key: String, CodingKey { case type, phase, x, y, button, count, dx, dy, text, key, shift, url, accept }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Key.self)
        func place(_ at: CGPoint) throws {
            try c.encode(at.x, forKey: .x)
            try c.encode(at.y, forKey: .y)
        }
        switch self {
        case let .pointer(phase, at, button, count):
            try c.encode("pointer", forKey: .type)
            try c.encode(phase, forKey: .phase)
            try place(at)
            try c.encode(button, forKey: .button)
            try c.encode(count, forKey: .count)
        case let .scroll(at, by):
            try c.encode("scroll", forKey: .type)
            try place(at)
            try c.encode(by.dx, forKey: .dx)
            try c.encode(by.dy, forKey: .dy)
        case let .text(text):
            try c.encode("text", forKey: .type)
            try c.encode(text, forKey: .text)
        case let .key(key, shift):
            try c.encode("key", forKey: .type)
            try c.encode(key, forKey: .key)
            try c.encode(shift, forKey: .shift)
        case .selectAll: try c.encode("selectAll", forKey: .type)
        case .back: try c.encode("back", forKey: .type)
        case .forward: try c.encode("forward", forKey: .type)
        case .reload: try c.encode("reload", forKey: .type)
        case let .go(url):
            try c.encode("go", forKey: .type)
            try c.encode(url, forKey: .url)
        case let .dialog(accept, text):
            try c.encode("dialog", forKey: .type)
            try c.encode(accept, forKey: .accept)
            try c.encodeIfPresent(text, forKey: .text)
        }
    }

    /// `queue` with `next` behind it. Only the last of several drags counts, and scrolling adds up, so a slow connection
    /// never falls behind.
    public static func queued(_ queue: [Self], _ next: Self) -> [Self] {
        switch (queue.last, next) {
        case (.pointer(.drag, _, _, _), .pointer(.drag, _, _, _)):
            queue.dropLast() + [next]
        case let (.scroll(_, before), .scroll(at, by)):
            queue.dropLast() + [.scroll(at: at, by: CGVector(dx: before.dx + by.dx, dy: before.dy + by.dy))]
        default:
            queue + [next]
        }
    }

    /// Keys that type nothing, by the name the screen's canvas gives them; Return and Tab too.
    private static let keys = [
        "return": "Enter", "tab": "Tab", "escape": "Escape", "delete": "Backspace", "forwardDelete": "Delete", "left": "ArrowLeft",
        "up": "ArrowUp", "right": "ArrowRight", "down": "ArrowDown", "home": "Home", "end": "End", "pageUp": "PageUp", "pageDown": "PageDown",
    ]

    /// What an event of the screen's canvas (`ScreenCanvas.send`) is to a page of `size`, shown at `scale`. Empty for one the
    /// page doesn't get.
    public static func of(_ event: [String: Any], page size: CGSize, scale: CGFloat) -> [Self] {
        let number = { (name: String) in (event[name] as? CGFloat) ?? 0 }
        let at = CGPoint(x: number("x") / max(size.width, 1), y: number("y") / max(size.height, 1))
        let button = event["button"] as? String ?? "left"
        let modifiers = event["modifiers"] as? [String] ?? []
        switch event["type"] as? String {
        case "click":
            let count = event["count"] as? Int ?? 1
            return [.pointer(.down, at: at, button: button, count: count), .pointer(.up, at: at, button: button, count: count)]
        case "down": return [.pointer(.down, at: at, button: button, count: 1)]
        case "move": return [.pointer(.drag, at: at, button: button, count: 1)]
        case "up": return [.pointer(.up, at: at, button: button, count: 1)]
        // As far as the finger went on the picture, which is smaller than the page.
        case "scroll": return [.scroll(at: at, by: CGVector(dx: number("dx") / max(scale, 0.01), dy: number("dy") / max(scale, 0.01)))]
        case "text": return (event["text"] as? String).map { [.text($0)] } ?? []
        case "key":
            let key = event["key"] as? String ?? ""
            if key == "a", modifiers.contains("cmd") || modifiers.contains("ctrl") { return [.selectAll] }
            guard let name = keys[key], modifiers.allSatisfy({ $0 == "shift" }) else { return [] }
            return [.key(name, shift: !modifiers.isEmpty)]
        default: return []
        }
    }
}
