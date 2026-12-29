import Foundation
import Testing
import TranscriberCore

private func sent(_ bytes: [UInt8], patience: Int32 = 60, close: Bool = true) throws -> [[Float]] {
    let pipe = Pipe()
    try pipe.fileHandleForWriting.write(contentsOf: Data(bytes))
    if close { try pipe.fileHandleForWriting.close() }
    return withExtendedLifetime(pipe) { Array(SpeechWindows(input: pipe.fileHandleForReading.fileDescriptor, patience: patience)) }
}

@Test func eachWindowArrivesWholeAndInOrder() throws {
    let windows = try sent([4, 0, 0, 0, 0x00, 0x40, 0x00, 0x80, 2, 0, 0, 0, 0xFF, 0x7F])
    #expect(windows == [[0.5, -1], [32767 / 32768]])
}

@Test func aBrokenOrOversizedRequestEndsTheHelper() throws {
    #expect(try sent([0, 0, 0, 0]).isEmpty)
    #expect(try sent([3, 0, 0, 0, 1, 2, 3]).isEmpty)
    #expect(try sent([8, 0, 0, 0, 1, 2]).isEmpty)
    // One sample more than 16 seconds.
    #expect(try sent([0x02, 0xD0, 0x07, 0x00] + [UInt8](repeating: 0, count: 60_000)).isEmpty)
}

@Test func anIdleHelperEndsAlthoughItsInputStaysOpen() throws {
    #expect(try sent([2, 0, 0, 0, 0, 0], patience: 1, close: false).count == 1)
}
