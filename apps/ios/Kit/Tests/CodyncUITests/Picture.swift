import UIKit

/// A window's pixels in greys, one a point. The words are in its layers; the glass is not, and has no part in this.
@MainActor struct Picture {
    let width: Int
    let pixels: [UInt8]

    init(of window: UIWindow) {
        let (width, height) = (Int(window.bounds.width), Int(window.bounds.height))
        var pixels = [UInt8](repeating: 255, count: width * height)
        pixels.withUnsafeMutableBytes { bytes in
            guard let context = CGContext(data: bytes.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width,
                                          space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return }
            context.translateBy(x: 0, y: CGFloat(height))
            context.scaleBy(x: 1, y: -1)
            window.layer.render(in: context)
        }
        self.width = width
        self.pixels = pixels
    }

    /// The window once it stopped changing.
    static func settled(of window: UIWindow) async -> Picture {
        var last = Picture(of: window)
        var same = 0
        for _ in 0..<60 where same < 3 {
            try? await Task.sleep(for: .milliseconds(50))
            let next = Picture(of: window)
            same = next.pixels == last.pixels ? same + 1 : 0
            last = next
        }
        return last
    }

    /// The smallest frame around the rows of points that differ, nil where none does. A few points alone are a button that
    /// lies half a point elsewhere.
    func difference(from other: Picture) -> CGRect? {
        var found = CGRect.null
        for row in stride(from: 0, to: pixels.count, by: width) {
            let differing = (0..<width).filter { abs(Int(pixels[row + $0]) - Int(other.pixels[row + $0])) > 24 }
            guard differing.count > 8, let first = differing.first, let last = differing.last else { continue }
            found = found.union(CGRect(x: first, y: row / width, width: last - first + 1, height: 1))
        }
        return found.isNull ? nil : found
    }
}
