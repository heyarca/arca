import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers
import Vision

// The picture side of a meeting snapshot, testable without a screen: the thumbnail the change test
// compares, the JPEG that is kept, and the text on it (on-device Vision OCR, nothing leaves the Mac).

public let thumbWidth = 16
public let thumbHeight = 9

/// 16x9 grayscale cells of the image, for `SnapshotPlan.changed`.
public func thumbnail(_ image: CGImage) -> [UInt8] {
    var pixels = [UInt8](repeating: 0, count: thumbWidth * thumbHeight)
    let drawn = pixels.withUnsafeMutableBytes { bytes -> Bool in
        guard let context = CGContext(data: bytes.baseAddress, width: thumbWidth, height: thumbHeight, bitsPerComponent: 8,
                                      bytesPerRow: thumbWidth, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0) else { return false }
        context.interpolationQuality = .medium
        context.draw(image, in: CGRect(x: 0, y: 0, width: thumbWidth, height: thumbHeight))
        return true
    }
    return drawn ? pixels : []
}

/// The size to capture a window at: its longest side at most `maxSide` points, never upscaled.
public func snapshotSize(width: Double, height: Double, maxSide: Double = 1600) -> (width: Int, height: Int) {
    let scale = min(1, maxSide / max(width, height, 1))
    return (max(1, Int((width * scale).rounded())), max(1, Int((height * scale).rounded())))
}

public func jpeg(_ image: CGImage, quality: Double = 0.72) -> Data? {
    let data = NSMutableData()
    guard let target = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
    CGImageDestinationAddImage(target, image, [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary)
    return CGImageDestinationFinalize(target) ? data as Data : nil
}

/// The text on the image, top to bottom, Korean and English, at most `bytes` UTF-8 bytes.
public func recognizeText(_ image: CGImage, bytes: Int = 2000) -> String {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.recognitionLanguages = ["ko-KR", "en-US"]
    request.usesLanguageCorrection = false
    guard (try? VNImageRequestHandler(cgImage: image).perform([request])) != nil else { return "" }
    var text = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: "\n")
    while text.utf8.count > bytes { text.removeLast() }
    return text
}
