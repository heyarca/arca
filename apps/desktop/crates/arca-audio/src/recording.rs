use crate::joining::{JoiningAudio, Timing};
use crate::lifecycle::{Event, Lifecycle, Phase, Snapshot};
use crate::opening::Opening;
use crate::parts::{Part, PartStore, RecordingArtifacts, duration};
use crate::session_fs::SessionDir;
use crate::source::{
    AudioSource, CaptureGate, Clock, MicrophoneSource, SourceEvent, SystemAudioSource,
};
use std::io;
use std::time::Duration;

/// More than a source queues, so one poll catches up with everything heard so far.
const POLL_PACKETS: usize = 1024;
/// A microphone that was heard and then delivers nothing for this long is lost.
const MICROPHONE_STALL: Duration = Duration::from_secs(2);
/// The first frames may take longer. A Bluetooth headset has to switch to its call mode first.
const FIRST_FRAMES: Duration = Duration::from_secs(5);

/// Owns one recording. Call from a Rust worker, not an audio callback or the UI thread.
/// The caller supplies a trusted parent directory and must be the session's only writer.
///
/// The microphone is the recording. System audio joins when it delivers, and nothing about it can
/// delay, block or end the recording.
pub struct Recording {
    lifecycle: Lifecycle,
    microphone: Box<dyn MicrophoneSource>,
    system_audio: Option<JoiningAudio>,
    clock: Box<dyn Clock>,
    store: Option<PartStore>,
    sealed_frames: u64,
    active: Option<ActivePart>,
    system_audio_issue: Option<io::Error>,
    opening: Opening,
}

struct ActivePart {
    part: Part,
    gate: CaptureGate,
    armed_at: Duration,
    last_mic: Option<Duration>,
    /// System audio could not be written, so this part goes on without it.
    microphone_only: bool,
}

impl Recording {
    pub fn new(
        microphone: Box<dyn MicrophoneSource>,
        system_audio: Option<Box<dyn SystemAudioSource>>,
        clock: Box<dyn Clock>,
    ) -> Self {
        Self {
            lifecycle: Lifecycle::default(),
            microphone,
            system_audio: system_audio.map(|source| JoiningAudio::new(source, Timing::default())),
            clock,
            store: None,
            sealed_frames: 0,
            active: None,
            system_audio_issue: None,
            opening: Opening::default(),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let active_frames = self
            .active
            .as_ref()
            .map_or(0, |active| active.part.frames());
        let over = matches!(
            self.lifecycle.phase(),
            Phase::Stopping | Phase::Finished | Phase::Failed
        );
        let system_audio = match (&self.system_audio, &self.active) {
            _ if over => false,
            (_, Some(active)) if active.microphone_only => false,
            (Some(system), _) => system.delivering(),
            (None, _) => false,
        };
        Snapshot {
            phase: self.lifecycle.phase(),
            elapsed: duration(self.sealed_frames + active_frames),
            system_audio,
            microphone_silent: self
                .active
                .as_ref()
                .is_some_and(|active| active.part.microphone_silent()),
        }
    }

    /// Whether there is a microphone to `poll`. Without one, `resume` opens it again.
    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }

    /// For another thread, in case the microphone gets stuck while it opens.
    pub fn opening(&self) -> Opening {
        self.opening.clone()
    }

    /// Why the recording has no system audio, once per reason and without device names. For logs.
    pub fn take_system_audio_issue(&mut self) -> Option<io::Error> {
        self.system_audio_issue
            .take()
            .or_else(|| self.system_audio.as_ref()?.take_issue())
    }

    /// Starts capture in a prepared, held session directory. Writes go
    /// through the directory's verified descriptors, never by re-opening an
    /// ambient path, so a parent renamed after validation cannot redirect
    /// them and finished artifacts refuse capture.
    pub fn start(&mut self, directory: &SessionDir) -> io::Result<()> {
        self.require_idle()?;
        self.transition(Event::Start)?;
        let result = PartStore::create(directory);
        self.store = Some(self.fail_on_error(result)?);
        self.open_part()
    }

    /// Repairs an unfinished recording without opening devices, writing
    /// through the held session directory. The caller may resume into a new
    /// part or stop to finalize only the recovered audio.
    pub fn recover(&mut self, directory: &SessionDir) -> io::Result<RecordingArtifacts> {
        self.require_idle()?;
        self.transition(Event::Recover)?;
        let result = PartStore::recover(directory);
        let (store, artifacts) = self.fail_on_error(result)?;
        self.store = Some(store);
        self.sealed_frames = artifacts.elapsed_frames();
        Ok(artifacts)
    }

    /// Writes what was heard since the last call. An error means the microphone is lost: what it
    /// delivered is saved, and the caller may `resume` with whatever microphone there is now.
    pub fn poll(&mut self) -> io::Result<Snapshot> {
        let now = self.clock.now();
        let Some(active) = &mut self.active else {
            return Ok(self.snapshot());
        };
        let mut delivered = false;
        let drained = drain(
            self.microphone.as_mut(),
            &mut active.part,
            POLL_PACKETS,
            &mut delivered,
        );
        if delivered {
            active.last_mic = Some(now);
        }
        let (heard, armed_at) = (active.last_mic, active.armed_at);
        self.join_system_audio();
        match drained {
            Err(Break::Changed) => self.device_changed()?,
            Err(issue) => self.seal_part(Some(issue))?,
            Ok(()) => {
                let (since, limit) = match heard {
                    Some(at) => (at, MICROPHONE_STALL),
                    None => (armed_at, FIRST_FRAMES),
                };
                if now.saturating_sub(since) >= limit {
                    self.transition(Event::Recover)?;
                    self.seal_part(None)?;
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "The microphone stopped delivering frames",
                    ));
                }
                if self.lifecycle.phase() != Phase::Recording && heard.is_some() {
                    self.transition(Event::Open)?;
                }
            }
        }
        Ok(self.snapshot())
    }

    pub fn pause(&mut self) -> io::Result<()> {
        self.transition(Event::Pause)?;
        self.seal_part(None)
    }

    pub fn resume(&mut self) -> io::Result<()> {
        if self.active.is_some()
            || !matches!(self.lifecycle.phase(), Phase::Paused | Phase::Recovering)
        {
            return Err(io::Error::other(
                "Recording is not paused or waiting for a device",
            ));
        }
        self.transition(Event::Recover)?;
        self.open_part()
    }

    /// Rebinds both sources and rotates both tracks together.
    pub fn device_changed(&mut self) -> io::Result<()> {
        if self.active.is_none() {
            return Err(io::Error::other("Recording has no active devices"));
        }
        self.transition(Event::Recover)?;
        self.seal_part(None)?;
        self.open_part()
    }

    pub fn stop(&mut self) -> io::Result<RecordingArtifacts> {
        self.transition(Event::Stop)?;
        self.seal_part(None)?;
        let result = self.store.as_ref().expect("No recording store").finish();
        let artifacts = self.fail_on_error(result)?;
        self.sealed_frames = artifacts.elapsed_frames();
        self.transition(Event::Finish)?;
        Ok(artifacts)
    }

    fn require_idle(&self) -> io::Result<()> {
        if self.lifecycle.phase() == Phase::Idle {
            Ok(())
        } else {
            Err(io::Error::other("Recording has already started"))
        }
    }

    fn open_part(&mut self) -> io::Result<()> {
        let gate = CaptureGate::default();
        self.open_microphone(|microphone| microphone.prepare(gate.clone()))?;
        let result = self.store.as_ref().expect("No recording store").new_part();
        let part = self.fail_on_error(result)?;
        self.open_microphone(|microphone| microphone.start())?;
        self.active = Some(ActivePart {
            part,
            gate: gate.clone(),
            armed_at: self.clock.now(),
            last_mic: None,
            microphone_only: false,
        });
        gate.open();
        // Only now. Opening system audio may wait for a person, and Core Audio has held up every
        // microphone that started after a waiting tap.
        if let Some(system) = &mut self.system_audio {
            system.start();
        }
        Ok(())
    }

    fn open_microphone(
        &mut self,
        step: impl FnOnce(&mut dyn MicrophoneSource) -> io::Result<()>,
    ) -> io::Result<()> {
        self.opening.begin();
        let result = step(self.microphone.as_mut());
        if !self.opening.finish() {
            return self.fail_on_error(Err(io::Error::other(
                "Given up while the microphone was opening",
            )));
        }
        if result.is_err() {
            self.stop_sources();
            self.transition(Event::Recover)?;
        }
        result
    }

    /// Drain the tap separately. The two queues can end at different times.
    fn join_system_audio(&mut self) {
        let (Some(system), Some(active)) = (&mut self.system_audio, &mut self.active) else {
            return;
        };
        let stretches = system.read();
        if !active.microphone_only
            && let Err(error) = active.part.join(stretches)
        {
            active.microphone_only = true;
            self.system_audio_issue = Some(error);
        }
    }

    fn seal_part(&mut self, issue: Option<Break>) -> io::Result<()> {
        self.stop_sources();
        let issue = match (issue, &mut self.active) {
            (None, Some(active)) => drain(
                self.microphone.as_mut(),
                &mut active.part,
                usize::MAX,
                &mut false,
            )
            .err(),
            // A source error has consumed its contiguous prefix. Do not write packets after it.
            (issue, _) => issue,
        };
        self.join_system_audio();
        let Some(active) = self.active.take() else {
            return Ok(());
        };
        self.sealed_frames += active.part.frames();
        let closed = active.part.close();
        self.fail_on_error(closed)?;
        match issue {
            Some(Break::Source(error)) => {
                self.transition(Event::Recover)?;
                Err(error)
            }
            Some(Break::Write(error)) => self.fail_on_error(Err(error)),
            _ => Ok(()),
        }
    }

    fn transition(&mut self, event: Event) -> io::Result<()> {
        self.lifecycle.apply(event)
    }

    fn fail_on_error<T>(&mut self, result: io::Result<T>) -> io::Result<T> {
        result.inspect_err(|_| {
            self.stop_sources();
            self.active.take();
            self.transition(Event::Fail)
                .expect("Failure outside a recording");
        })
    }

    fn stop_sources(&mut self) {
        if let Some(active) = &self.active {
            active.gate.close();
        }
        self.microphone.stop();
        if let Some(system) = &mut self.system_audio {
            system.stop();
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.stop_sources();
    }
}

enum Break {
    Changed,
    Source(io::Error),
    Write(io::Error),
}

fn drain(
    source: &mut dyn AudioSource,
    part: &mut Part,
    limit: usize,
    delivered: &mut bool,
) -> Result<(), Break> {
    for _ in 0..limit {
        match source.try_read().map_err(Break::Source)? {
            Some(SourceEvent::Pcm(packet)) => {
                let has_frames = !packet.samples.is_empty();
                if has_frames {
                    part.anchor_microphone(source.capture_time());
                }
                part.write(packet).map_err(Break::Write)?;
                *delivered |= has_frames;
            }
            Some(SourceEvent::DeviceChanged) if limit != usize::MAX => return Err(Break::Changed),
            Some(SourceEvent::DeviceChanged) => {}
            None => break,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
