# Arca desktop audio

`Recording` owns one capture on a Rust worker. Construct it with a
`MicrophoneSource`, optional `SystemAudioSource`, and `Clock`. The worker calls
`start`, polls regularly, and handles `pause`, `resume`, and `stop`. Native
callbacks queue PCM; only the worker writes files. `Snapshot` contains phase and
elapsed time, not audio. Keep the source traits, PCM packets, and file access in
Rust; publish only status through IPC.

## Recording parts

The part directories, filenames, and PCM format match Swift `RecordingParts`
and `ChannelWriter`: `microphone.caf` and `systemAudio.caf` in the recording
root, then in `part-1/`, `part-2/`, and so on. Each is mono, signed 16-bit
little-endian PCM at 16 kHz. Keeping the same layout means a future importer for
these Swift PCM recordings can register the files without re-encoding. Swift
session metadata, `mixed.caf`, and compacted M4A assets are outside this contract.

CAF data runs to EOF, so a process crash needs no container rewrite. Recovery
retains complete frames, trims a torn sample, and discards a partial header
that cannot contain PCM. A resumed or rebound capture writes new parts, leaving
prior audio unchanged. When both channels are enabled, they rotate together but
are never mixed. A route change seals the old part and tries the new route once.
If opening the new route fails, the worker may retry `resume` or finalize with
`stop`. Opening a crashed recording does not start either device.

Desktop finalization differs from Swift consolidation: it closes and syncs the
parts, then atomically creates a `finished` marker. `RecordingArtifacts` lists
playable files in numeric part order. The parts remain authoritative; stop does
not duplicate the audio on disk or risk replaying a partly completed merge.
Track durations are derived from their frames. The live timer uses the monotonic
clock and excludes pauses and rebinds; after a crash it restarts from recovered
PCM duration. The caller owns session discovery and enforces one writer per
recording directory.

Microphone maps to Me and system audio maps to Other. `label_utterance` emits one
label for each identified utterance and prefers the direct system copy when both
channels heard it. Matching transcripts across channels belongs to P3b; the
capture stage preserves both tracks and does not guess which audio is echo.

## macOS binding spike

- [`cpal` 0.18.2](https://docs.rs/crate/cpal/0.18.2), Apache-2.0, provides
  microphone input. The adapter monitors the default input and reacts to stream
  invalidation without routing capture through IPC.
- [`objc2-core-audio` 0.3.2](https://docs.rs/crate/objc2-core-audio/0.3.2),
  Zlib, Apache-2.0, or MIT, exposes `AudioHardwareCreateProcessTap`,
  `CATapDescription`, and `AudioDeviceCreateIOProcIDWithBlock`. CPAL already
  uses the same bindings on macOS. The desktop adapter uses them directly to
  control the aggregate and follow the Swift implementation.
- [`cidre` 0.30.1](https://docs.rs/crate/cidre/0.30.1), MIT, also exposes the
  process tap and ships a Core Audio example. Its higher-level wrappers are
  useful, but would add a second family of Apple bindings to this crate.

`AudioHardwareCreateProcessTap` is available from macOS 14.2; Arca's platform
floor is macOS 15.0. The shipping Swift order is: create a private, unmuted
stereo-global tap without changing exclusivity; read the tap format; use a
physical output UID as the aggregate main subdevice; set tap drift compensation
and auto-start; register a direct IOProc on a dispatch queue; start the device.
Teardown stops the device, destroys the IOProc, destroys the aggregate, then
destroys the tap. Unlike the Swift implementation, this adapter requires an
output-only clock anchor, using built-in output if necessary. It rejects extra
input buffers rather than risk recording a duplex device's microphone as
system audio.

The focused Rust tests use only synthetic PCM. P3a needs a Developer ID signed,
notarized, and stapled build verified on a second Mac. On that build, check
fresh microphone and system-audio consent prompts with
`NSMicrophoneUsageDescription` and `NSAudioCaptureUsageDescription`, denial and
later grant, an actual meeting app's system audio, route changes with headphones
and duplex hardware, sleep and wake, long capture, and teardown. Also verify
that recording, recovery, and playback work with networking unavailable.
Successful compilation does not prove any of those runtime behaviors.
