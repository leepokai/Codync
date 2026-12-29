@testable import CodyncKit
import CoreGraphics
import Foundation
import Testing

struct BrowserInputTests {
    private let page = CGSize(width: 1000, height: 500)

    private func inputs(_ event: [String: Any], scale: CGFloat = 0.5) -> [BrowserInput] { BrowserInput.of(event, page: page, scale: scale) }

    private func json(_ input: BrowserInput) throws -> NSDictionary {
        try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(input)) as? NSDictionary)
    }

    @Test func `a tap presses and lifts where the finger was, as a part of the page`() throws {
        let tap = inputs(["type": "click", "x": CGFloat(250), "y": CGFloat(250), "button": "left", "count": 2, "modifiers": [String]()])
        #expect(tap.count == 2)
        #expect(try json(tap[0]) == ["type": "pointer", "phase": "down", "x": 0.25, "y": 0.5, "button": "left", "count": 2])
        #expect(try json(tap[1])["phase"] as? String == "up")
    }

    @Test func `scrolling follows the finger however small the picture is`() throws {
        let scrolled = inputs(["type": "scroll", "x": CGFloat(0), "y": CGFloat(500), "dx": CGFloat(0), "dy": CGFloat(30), "units": "pixel"])
        #expect(try json(#require(scrolled.first)) == ["type": "scroll", "x": 0, "y": 1, "dx": 0, "dy": 60])
    }

    @Test func `keys go by the page's names, and shortcuts of the computer don't reach it`() throws {
        #expect(inputs(["type": "key", "key": "return", "modifiers": [String]()]) == [.key("Enter", shift: false)])
        #expect(inputs(["type": "key", "key": "tab", "modifiers": ["shift"]]) == [.key("Tab", shift: true)])
        #expect(inputs(["type": "key", "key": "a", "modifiers": ["cmd"]]) == [.selectAll])
        #expect(inputs(["type": "key", "key": "q", "modifiers": ["cmd"]]).isEmpty)
        #expect(try json(.dialog(accept: true, text: nil)) == ["type": "dialog", "accept": true])
    }

    @Test func `a slow connection gets the last drag and the whole scroll`() {
        let drag = { (x: CGFloat) in BrowserInput.pointer(.drag, at: CGPoint(x: x, y: 0), button: "left", count: 1) }
        let scroll = { (dy: CGFloat) in BrowserInput.scroll(at: .zero, by: CGVector(dx: 0, dy: dy)) }
        let queue = [drag(0.1), drag(0.2), scroll(5), scroll(7), .text("a"), .text("b")].reduce([], BrowserInput.queued)
        #expect(queue == [drag(0.2), scroll(12), .text("a"), .text("b")])
    }
}
