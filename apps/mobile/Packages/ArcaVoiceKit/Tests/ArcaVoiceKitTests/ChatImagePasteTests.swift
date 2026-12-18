#if os(macOS)
import XCTest
import AppKit
import ImageIO
import UniformTypeIdentifiers
@testable import ArcaVoiceCore
@testable import Intelligence

final class ChatImagePasteTests: XCTestCase {
    func testPasteShortcutUsesCommandCharactersAndIgnoresCapsLock() {
        XCTAssertTrue(ChatImagePaste.isPasteShortcut(characters: "v", modifiers: .command))
        XCTAssertTrue(ChatImagePaste.isPasteShortcut(characters: "V", modifiers: [.command, .capsLock]))
        XCTAssertTrue(ChatImagePaste.isPasteShortcut(characters: "v", modifiers: [.command, .numericPad]))
        for flags: NSEvent.ModifierFlags in [[], .shift, [.command, .shift], [.command, .option], [.command, .control]] {
            XCTAssertFalse(ChatImagePaste.isPasteShortcut(characters: "v", modifiers: flags))
        }
        for characters in [nil, "ㅍ", "м", "x"] {
            XCTAssertFalse(ChatImagePaste.isPasteShortcut(characters: characters, modifiers: .command))
        }
    }

    /// A 2400×1200 PNG, like a Retina screenshot — big enough to prove the downscale.
    private func png(width: Int = 2400, height: Int = 1200) -> Data {
        let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height,
                                   bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                   colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        NSColor.orange.setFill()
        NSRect(x: 0, y: 0, width: width, height: height).fill()
        NSGraphicsContext.restoreGraphicsState()
        return rep.representation(using: .png, properties: [:])!
    }

    private func pixelSize(_ jpeg: Data) -> (Int, Int)? {
        guard let source = CGImageSourceCreateWithData(jpeg as CFData, nil),
              let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let w = props[kCGImagePropertyPixelWidth] as? Int,
              let h = props[kCGImagePropertyPixelHeight] as? Int else { return nil }
        return (w, h)
    }

    func testClipboardScreenshotBecomesABoundedJPEG() throws {
        // ⌘⌃⇧4 puts PNG (and TIFF) bytes on the pasteboard, no file behind it.
        let contents = ChatImagePaste.Contents(imageData: [png()])
        XCTAssertTrue(contents.hasImage)
        let jpeg = try XCTUnwrap(contents.jpeg)
        XCTAssertEqual(Array(jpeg.prefix(2)), [0xFF, 0xD8], "JPEG magic")
        let size = try XCTUnwrap(pixelSize(jpeg))
        XCTAssertEqual(max(size.0, size.1), ChatImagePaste.maxPixels)
    }

    func testTIFFBytesAttach() throws {
        let tiff = try XCTUnwrap(NSImage(data: png(width: 200, height: 100))?.tiffRepresentation)
        let contents = ChatImagePaste.Contents(imageData: [tiff])
        XCTAssertTrue(contents.hasImage)
        XCTAssertEqual(contents.jpeg.flatMap(pixelSize)?.0, 200, "small images are not upscaled")
    }

    func testHEICAndGIFDecodeAndMetadataDoesNotSurvive() throws {
        let input = try XCTUnwrap(CGImageSourceCreateWithData(png(width: 120, height: 80) as CFData, nil))
        let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(input, 0, nil))
        for type in [UTType.heic.identifier, UTType.gif.identifier, UTType.jpeg.identifier] {
            let encoded = NSMutableData()
            let destination = try XCTUnwrap(CGImageDestinationCreateWithData(encoded, type as CFString, 1, nil))
            CGImageDestinationAddImage(destination, image, [
                kCGImagePropertyTIFFDictionary: [kCGImagePropertyTIFFArtist: "Synthetic artist"],
                kCGImagePropertyGPSDictionary: [kCGImagePropertyGPSLatitude: 1.0, kCGImagePropertyGPSLatitudeRef: "N"],
            ] as CFDictionary)
            XCTAssertTrue(CGImageDestinationFinalize(destination))
            let jpeg = try XCTUnwrap(ChatImagePaste.jpeg(fromImageData: encoded as Data), type)
            XCTAssertEqual(pixelSize(jpeg)?.0, 120)
            let output = try XCTUnwrap(CGImageSourceCreateWithData(jpeg as CFData, nil))
            let properties = try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(output, 0, nil) as? [CFString: Any])
            XCTAssertNil(properties[kCGImagePropertyGPSDictionary])
            let tiff = properties[kCGImagePropertyTIFFDictionary] as? [CFString: Any]
            XCTAssertNil(tiff?[kCGImagePropertyTIFFArtist])
        }
    }

    func testPDFFileOnClipboardDoesNotBecomeAnAttachment() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".pdf")
        let data = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 120, height: 80)
        let consumer = try XCTUnwrap(CGDataConsumer(data: data))
        let context = try XCTUnwrap(CGContext(consumer: consumer, mediaBox: &box, nil))
        context.beginPDFPage(nil)
        context.endPDFPage()
        context.closePDF()
        try (data as Data).write(to: url)
        defer { try? FileManager.default.removeItem(at: url) }
        let contents = ChatImagePaste.Contents(fileURLs: [url], imageData: [png(width: 10, height: 10)])
        XCTAssertFalse(contents.hasImage)
        XCTAssertNil(contents.jpeg)
    }

    func testCopiedImageFileAttachesAndANonImageFileDoesNot() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let image = dir.appendingPathComponent("shot.png")
        try png(width: 300, height: 200).write(to: image)
        let icon = try XCTUnwrap(NSImage(data: png(width: 32, height: 32))?.tiffRepresentation)

        let imageFile = ChatImagePaste.Contents(fileURLs: [image], hasText: true, imageData: [icon])
        XCTAssertTrue(imageFile.hasImage, "a copied image file attaches even though Finder adds its name as text")
        XCTAssertEqual(imageFile.jpeg.flatMap(pixelSize)?.0, 300, "the file, not Finder's 32px icon")

        let text = dir.appendingPathComponent("notes.txt")
        try Data("hello".utf8).write(to: text)
        let textFile = ChatImagePaste.Contents(fileURLs: [text], hasText: true, imageData: [icon])
        XCTAssertFalse(textFile.hasImage)
        XCTAssertNil(textFile.jpeg)
    }

    func testPlainTextStaysText() {
        XCTAssertFalse(ChatImagePaste.Contents(hasText: true).hasImage)
        // Rich text from a web page: text and an image together pastes as text.
        XCTAssertFalse(ChatImagePaste.Contents(hasText: true, imageData: [png(width: 10, height: 10)]).hasImage)
        XCTAssertNil(ChatImagePaste.Contents().jpeg)
    }

    /// The pasted JPEG is what the model receives: the same `send(image:)`
    /// path as the + button puts it in the request as a base64 image block.
    func testPastedImageReachesTheClaudeRequest() throws {
        let jpeg = try XCTUnwrap(ChatImagePaste.Contents(imageData: [png(width: 400, height: 300)]).jpeg)
        let wire = ClaudeChat.wireMessage(ChatMessage(role: .user, parts: [.image(jpeg), .text("이 화면 뭐가 문제야?")]))
        let content = try XCTUnwrap(wire["content"] as? [[String: Any]])
        XCTAssertEqual(content.first?["type"] as? String, "image")
        let source = try XCTUnwrap(content.first?["source"] as? [String: Any])
        XCTAssertEqual(source["media_type"] as? String, "image/jpeg")
        XCTAssertEqual(source["data"] as? String, jpeg.base64EncodedString())
        XCTAssertEqual(content.last?["text"] as? String, "이 화면 뭐가 문제야?")
    }

    func testPasteboardReadsOnlyTheChosenRepresentation() throws {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let png = png(width: 12, height: 8)
        let tiff = try XCTUnwrap(NSImage(data: png)?.tiffRepresentation)
        let provider = ImageDataProvider(data: [.png: png, .tiff: tiff])
        func publish(text: Bool) throws {
            pasteboard.clearContents()
            let item = NSPasteboardItem()
            item.setDataProvider(provider, forTypes: [.png, .tiff])
            if text { item.setString("Keep this text", forType: .string) }
            guard pasteboard.writeObjects([item]) else { throw XCTSkip("No pasteboard server") }
        }
        try publish(text: true)
        let richText = ChatImagePaste.Contents(pasteboard)
        XCTAssertFalse(richText.hasImage)
        XCTAssertNil(richText.jpeg)
        XCTAssertTrue(provider.reads.isEmpty)
        try publish(text: false)
        let screenshot = ChatImagePaste.Contents(pasteboard)
        XCTAssertTrue(screenshot.hasImage)
        XCTAssertEqual(screenshot.jpeg.flatMap(pixelSize)?.0, 12)
        XCTAssertEqual(provider.reads, [.png])
    }

    func testPasteboardTriesTheNextFormatOnlyAfterMissingOrInvalidData() throws {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let tiff = try XCTUnwrap(NSImage(data: png(width: 24, height: 12))?.tiffRepresentation)
        let jpeg = try XCTUnwrap(ChatImagePaste.jpeg(fromImageData: png(width: 48, height: 24)))
        let jpegType = NSPasteboard.PasteboardType(UTType.jpeg.identifier)
        for preferred in [nil, Data("invalid PNG".utf8)] {
            pasteboard.clearContents()
            var images: [NSPasteboard.PasteboardType: Data] = [.tiff: tiff, jpegType: jpeg]
            images[.png] = preferred
            let provider = ImageDataProvider(data: images)
            let item = NSPasteboardItem()
            item.setDataProvider(provider, forTypes: [.png, .tiff, jpegType])
            guard pasteboard.writeObjects([item]) else { throw XCTSkip("No pasteboard server") }
            let contents = ChatImagePaste.Contents(pasteboard)
            XCTAssertTrue(contents.hasImage)
            XCTAssertEqual(contents.jpeg.flatMap(pixelSize)?.0, 24)
            XCTAssertEqual(provider.reads, [.png, .tiff])
        }
    }

    func testPasteboardFileURLSkipsAdvertisedImageData() throws {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
        try png(width: 36, height: 18).write(to: url)
        defer { try? FileManager.default.removeItem(at: url) }
        let provider = ImageDataProvider(data: [.png: png(width: 12, height: 8)])
        let item = NSPasteboardItem()
        item.setDataProvider(provider, forTypes: [.png])
        item.setString(url.absoluteString, forType: .fileURL)
        item.setString(url.lastPathComponent, forType: .string)
        pasteboard.clearContents()
        guard pasteboard.writeObjects([item]) else { throw XCTSkip("No pasteboard server") }
        let contents = ChatImagePaste.Contents(pasteboard)
        XCTAssertEqual(contents.fileURLs, [url])
        XCTAssertEqual(contents.jpeg.flatMap(pixelSize)?.0, 36)
        XCTAssertTrue(provider.reads.isEmpty)
    }

    func testReadsARealPasteboard() throws {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        pasteboard.clearContents()
        guard pasteboard.setData(png(width: 120, height: 80), forType: .png) else {
            throw XCTSkip("No pasteboard server in this session (headless runner).")
        }
        let contents = ChatImagePaste.Contents(pasteboard)
        XCTAssertTrue(contents.hasImage)
        XCTAssertEqual(contents.jpeg.flatMap(pixelSize)?.0, 120)
    }
}

private final class ImageDataProvider: NSObject, NSPasteboardItemDataProvider {
    let data: [NSPasteboard.PasteboardType: Data]
    var reads: [NSPasteboard.PasteboardType] = []
    init(data: [NSPasteboard.PasteboardType: Data]) { self.data = data }
    func pasteboard(_ pasteboard: NSPasteboard?, item: NSPasteboardItem, provideDataForType type: NSPasteboard.PasteboardType) {
        reads.append(type)
        if let data = data[type] { item.setData(data, forType: type) }
    }
}
#endif
