import Darwin

/// What the daemon sends in live mode: a little-endian byte count, then that much mono 16 kHz PCM16.
/// The same framing as the Whisper decoder in apps/electron/scripts/talk-decoder.
public struct SpeechWindows: Sequence, IteratorProtocol {
    private let input: Int32
    private let patience: Int32

    /// Ends after `patience` seconds without a request, so that an idle helper gives its memory back.
    public init(input: Int32, patience: Int32 = 60) {
        self.input = input
        self.patience = patience
    }

    /// Samples between -1 and 1. Nil at the end of the input and after a request that is not a speech window.
    public mutating func next() -> [Float]? {
        var request = pollfd(fd: input, events: Int16(POLLIN), revents: 0)
        guard poll(&request, 1, patience * 1000) > 0, let count = read(4) else { return nil }
        let bytes = count.reversed().reduce(0) { $0 << 8 | Int($1) }
        guard bytes > 0, bytes % 2 == 0, bytes <= 16 * 16000 * 2, let pcm = read(bytes) else { return nil }
        return stride(from: 0, to: bytes, by: 2).map {
            Float(Int16(bitPattern: UInt16(pcm[$0]) | UInt16(pcm[$0 + 1]) << 8)) / 32768
        }
    }

    private func read(_ count: Int) -> [UInt8]? {
        var data = [UInt8](repeating: 0, count: count)
        var done = 0
        while done < count {
            let got = data.withUnsafeMutableBytes { Darwin.read(input, $0.baseAddress! + done, count - done) }
            if got > 0 { done += got } else if got == 0 || errno != EINTR { return nil }
        }
        return data
    }
}
