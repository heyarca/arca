use crate::lifecycle::{Event, Lifecycle, Phase, Snapshot};
use crate::parts::{Channel, Part, PartStore, RecordingArtifacts, duration};
use crate::session_fs::SessionDir;
use crate::source::{
    AudioSource, CaptureGate, Clock, MicrophoneSource, SourceEvent, SystemAudioSource,
};
use std::io;
use std::time::Duration;

const POLL_PACKETS_PER_CHANNEL: usize = 32;
const SOURCE_STALL_TIMEOUT: Duration = Duration::from_secs(2);

/// Owns one recording. Call from a Rust worker, not an audio callback or the UI thread.
/// The caller supplies a trusted parent directory and must be the session's only writer.
pub struct Recording {
    lifecycle: Lifecycle,
    microphone: Box<dyn MicrophoneSource>,
    system_audio: Option<Box<dyn SystemAudioSource>>,
    clock: Box<dyn Clock>,
    store: Option<PartStore>,
    sealed_frames: u64,
    active: Option<ActivePart>,
}

struct ActivePart {
    part: Part,
    gate: CaptureGate,
    armed_at: Duration,
    last_mic: Option<Duration>,
    last_system: Option<Duration>,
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
            system_audio,
            clock,
            store: None,
            sealed_frames: 0,
            active: None,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let active_frames = self
            .active
            .as_ref()
            .map_or(0, |active| active.part.frames());
        Snapshot {
            phase: self.lifecycle.phase(),
            elapsed: duration(self.sealed_frames + active_frames),
        }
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

    pub fn poll(&mut self) -> io::Result<Snapshot> {
        let now = self.clock.now();
        if let Some(active) = &mut self.active {
            if let Some(issue) = active.drain(
                self.microphone.as_mut(),
                self.system_audio.as_deref_mut(),
                now,
            ) {
                if matches!(issue.1, Break::Changed) {
                    self.device_changed()?;
                } else {
                    self.seal_part(Some(issue))?;
                }
            } else {
                let required = [
                    Some(active.last_mic),
                    self.system_audio.as_ref().map(|_| active.last_system),
                ];
                let last_required = required
                    .iter()
                    .flatten()
                    .map(|at| at.unwrap_or(active.armed_at))
                    .min()
                    .expect("No required microphone");
                if now.saturating_sub(last_required) >= SOURCE_STALL_TIMEOUT {
                    self.transition(Event::Recover)?;
                    self.seal_part(None)?;
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "A required audio source stopped delivering frames",
                    ));
                }
                if self.lifecycle.phase() != Phase::Recording
                    && required.into_iter().flatten().all(|at| at.is_some())
                {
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
        let prepared = self.microphone.prepare(gate.clone()).and_then(|()| {
            self.system_audio
                .as_mut()
                .map_or(Ok(()), |system| system.prepare(gate.clone()))
        });
        self.device_open_result(prepared)?;
        let result = self
            .store
            .as_ref()
            .expect("No recording store")
            .new_part(self.system_audio.is_some());
        let part = self.fail_on_error(result)?;
        // Start the tap before the mic in case the OS defers system consent until start.
        let started = self
            .system_audio
            .as_mut()
            .map_or(Ok(()), |system| system.start())
            .and_then(|()| self.microphone.start());
        self.device_open_result(started)?;
        self.active = Some(ActivePart {
            part,
            gate: gate.clone(),
            armed_at: self.clock.now(),
            last_mic: None,
            last_system: None,
        });
        gate.open();
        Ok(())
    }

    fn device_open_result(&mut self, result: io::Result<()>) -> io::Result<()> {
        if result.is_err() {
            self.stop_sources();
            self.transition(Event::Recover)?;
        }
        result
    }

    fn seal_part(&mut self, mut issue: Option<(Channel, Break)>) -> io::Result<()> {
        self.stop_sources();
        let Some(mut active) = self.active.take() else {
            return Ok(());
        };
        for (channel, source) in [
            (
                Channel::Microphone,
                Some(self.microphone.as_mut() as &mut dyn AudioSource),
            ),
            (
                Channel::SystemAudio,
                self.system_audio
                    .as_mut()
                    .map(|s| s.as_mut() as &mut dyn AudioSource),
            ),
        ] {
            // A source error has consumed its contiguous prefix. Do not write
            // packets after that error, but independently save the other track.
            if issue.as_ref().is_some_and(|(failed, _)| *failed == channel) {
                continue;
            }
            if let Some(source) = source
                && let Err(found) = drain(source, &mut active.part, channel, usize::MAX, &mut None)
                && (issue.is_none() || matches!(found, Break::Write(_)))
            {
                issue = Some((channel, found));
            }
        }
        self.sealed_frames += active.part.frames();
        let closed = active.part.close();
        self.fail_on_error(closed)?;
        match issue {
            Some((_, Break::Source(error))) => {
                self.transition(Event::Recover)?;
                Err(error)
            }
            Some((_, Break::Write(error))) => self.fail_on_error(Err(error)),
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

impl ActivePart {
    fn drain(
        &mut self,
        mic: &mut dyn MicrophoneSource,
        system: Option<&mut (dyn SystemAudioSource + 'static)>,
        now: Duration,
    ) -> Option<(Channel, Break)> {
        for (channel, source, last) in [
            (
                Channel::Microphone,
                Some(mic as &mut dyn AudioSource),
                &mut self.last_mic,
            ),
            (
                Channel::SystemAudio,
                system.map(|source| source as &mut dyn AudioSource),
                &mut self.last_system,
            ),
        ] {
            if let Some(source) = source {
                let mut delivered = None;
                let result = drain(
                    source,
                    &mut self.part,
                    channel,
                    POLL_PACKETS_PER_CHANNEL,
                    &mut delivered,
                );
                if delivered.is_some() {
                    *last = Some(now);
                }
                if let Err(issue) = result {
                    return Some((channel, issue));
                }
            }
        }
        None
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
    channel: Channel,
    limit: usize,
    delivered: &mut Option<()>,
) -> Result<(), Break> {
    for _ in 0..limit {
        match source.try_read().map_err(Break::Source)? {
            Some(SourceEvent::Pcm(packet)) => {
                let has_frames = !packet.samples.is_empty();
                part.write(channel, packet).map_err(Break::Write)?;
                if has_frames {
                    *delivered = Some(());
                }
            }
            Some(SourceEvent::DeviceChanged) if limit != usize::MAX => return Err(Break::Changed),
            Some(SourceEvent::DeviceChanged) => {}
            None => break,
        }
    }
    Ok(())
}
