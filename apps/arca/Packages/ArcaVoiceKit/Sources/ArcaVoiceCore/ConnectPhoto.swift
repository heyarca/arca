import Foundation
import ImageIO
import CoreGraphics
import UniformTypeIdentifiers

/// Turns a picked image into the relay's card photo: a JPEG of at most 150 KB.
public enum ConnectPhoto {
    /// Downscales (longest side at most `maxPixels`) and compresses until the
    /// JPEG fits `ConnectRules.maxPhotoBytes`. nil when `data` is not an image.
    public static func jpeg(from data: Data, maxPixels: Int = 1024) -> Data? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        var side = maxPixels
        while side >= 128 {
            guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: side,
            ] as CFDictionary) else { return nil }
            for quality in [0.85, 0.7, 0.55, 0.4] {
                if let out = encode(image, quality: quality), out.count <= ConnectRules.maxPhotoBytes { return out }
            }
            side = side * 3 / 4
        }
        return nil
    }

    static func encode(_ image: CGImage, quality: Double) -> Data? {
        guard let out = CFDataCreateMutable(nil, 0),
              let destination = CGImageDestinationCreateWithData(out, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(destination, image, [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary)
        guard CGImageDestinationFinalize(destination) else { return nil }
        return out as Data
    }
}
