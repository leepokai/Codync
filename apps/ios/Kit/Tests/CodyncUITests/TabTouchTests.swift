import CoreGraphics
import Testing
@testable import CodyncUI

struct TabTouchTests {
    private let touch = TabTouch(count: 3, place: CGSize(width: 86, height: 52))
    private func slid(_ ways: CGSize...) -> TabTouch {
        var touch = touch
        ways.forEach { touch.moved(by: $0) }
        return touch
    }

    @Test func theGroundFollowsTheFingerAndStopsAtTheOutermostTabs() {
        #expect(touch.ground(at: CGPoint(x: 100, y: 26)) == 100)
        #expect(touch.ground(at: CGPoint(x: -40, y: 26)) == 43)
        #expect(touch.ground(at: CGPoint(x: 400, y: 26)) == 215)
    }

    @Test func aTapPicksItsTabAlsoTheOneInFront() {
        let tap = slid(.zero, CGSize(width: 4, height: 3))
        #expect(tap.picked(at: CGPoint(x: 10, y: 26), front: 0) == 0)
        #expect(tap.picked(at: CGPoint(x: 130, y: 26), front: 0) == 1)
    }

    @Test func aSlidePicksTheTabItEndsOnUnlessThatIsInFront() {
        let slide = slid(.zero, CGSize(width: 90, height: 0), CGSize(width: 5, height: 0))
        #expect(slide.picked(at: CGPoint(x: 200, y: 26), front: 0) == 2)
        #expect(slide.picked(at: CGPoint(x: 48, y: 26), front: 0) == nil, "no second tap: it came back")
        let whereItBegan = slid(.zero, CGSize(width: 90, height: 0), .zero)
        #expect(whereItBegan.picked(at: CGPoint(x: 43, y: 26), front: 0) == nil, "nor to the very point")
    }

    @Test func aFingerThatLeftTheRowPicksNothing() {
        let away = slid(.zero, CGSize(width: 0, height: -120))
        #expect(away.ground(at: CGPoint(x: 130, y: -94)) == nil)
        #expect(away.picked(at: CGPoint(x: 130, y: -94), front: 0) == nil)
    }

    @Test func theNextTouchStartsAsATap() {
        var touch = slid(.zero, CGSize(width: 90, height: 0))
        touch.ended()
        touch.moved(by: .zero)
        #expect(!touch.slides)
    }
}
