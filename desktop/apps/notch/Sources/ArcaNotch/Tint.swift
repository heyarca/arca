import AppKit
import NotchCore

/// The body art in the saved character color: the app's gradient map (NotchCore.characterTables) run
/// once over the PNG's pixels. 512×512, so a color change costs a few milliseconds.
func tintedBody(_ source: NSImage?, hex: String?) -> NSImage? {
    guard let source, let hex, let tables = characterTables(hex),
          let cg = source.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return source }
    let w = cg.width, h = cg.height
    var pixels = [UInt8](repeating: 0, count: w * h * 4)
    let space = CGColorSpace(name: CGColorSpace.sRGB)!
    let drawn = pixels.withUnsafeMutableBytes { buffer -> Bool in
        guard let ctx = CGContext(data: buffer.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: space,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
        return true
    }
    guard drawn else { return source }
    for i in stride(from: 0, to: pixels.count, by: 4) {
        let a = Double(pixels[i + 3]) / 255
        guard a > 0 else { continue }
        // Premultiplied in, premultiplied out.
        let (r, g, b) = tint(Double(pixels[i]) / 255 / a, Double(pixels[i + 1]) / 255 / a, Double(pixels[i + 2]) / 255 / a, with: tables)
        pixels[i] = UInt8((r * a * 255).rounded()); pixels[i + 1] = UInt8((g * a * 255).rounded()); pixels[i + 2] = UInt8((b * a * 255).rounded())
    }
    let image = pixels.withUnsafeMutableBytes { buffer -> CGImage? in
        CGContext(data: buffer.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: space,
                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage()
    }
    return image.map { NSImage(cgImage: $0, size: source.size) } ?? source
}
