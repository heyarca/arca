import Foundation

/// Decides, without asking, whether a recording should leave the system's
/// default input for the built-in microphone. Pure so it can be tested
/// without CoreAudio.
public enum MicInputPolicy {
    public enum Transport: Equatable, Sendable {
        case builtIn, usb, bluetooth, virtual, aggregate, other
    }

    /// Loopback and meeting-app devices that nobody speaks into. Some report a
    /// plain transport, so the name is checked too.
    static let virtualNameHints = ["blackhole", "zoomaudio", "zoom audio", "teams audio", "microsoft teams",
                                   "loopback", "soundflower", "aggregate", "multi-output", "background music"]

    /// At record start: true when the default input should be swapped for the
    /// built-in mic. Bluetooth is swapped too: its mic drags the system into
    /// low-quality call audio and records from across the room.
    public static func useBuiltInAtStart(transport: Transport, name: String, builtInAvailable: Bool) -> Bool {
        guard builtInAvailable else { return false }
        switch transport {
        case .builtIn: return false
        case .virtual, .aggregate, .bluetooth: return true
        case .usb, .other:
            let lowered = name.lowercased()
            return virtualNameHints.contains { lowered.contains($0) }
        }
    }

    /// While recording: what to do after `silentSeconds` of exact digital
    /// zeros. A real mic never delivers exact zeros, even in a quiet room.
    public enum SilenceAction: Equatable, Sendable { case keepListening, switchToBuiltIn, tellPerson }

    public static func onSilence(silentSeconds: Double, grace: Double = 6,
                                 alreadyBuiltIn: Bool, builtInAvailable: Bool) -> SilenceAction {
        guard silentSeconds >= grace else { return .keepListening }
        return !alreadyBuiltIn && builtInAvailable ? .switchToBuiltIn : .tellPerson
    }
}
