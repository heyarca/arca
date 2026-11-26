use crate::lifecycle::{Event, Lifecycle, Phase, Snapshot};
use crate::parts::{Channel, Part, PartStore, RecordingArtifacts};
use crate::source::{AudioSource, Clock, MicrophoneSource, SourceEvent, SystemAudioSource};
use std::io;
use std::path::Path;

const POLL_PACKETS_PER_CHANNEL: usize = 32;

/// Owns one recording. Call from a Rust worker, not an audio callback or the UI thread.
/// The caller supplies a fresh directory and must be its only writer.
pub struct Recording {
    lifecycle: Lifecycle,
    microphone: Box<dyn MicrophoneSource>,
    system_audio: Option<Box<dyn SystemAudioSource>>,
    clock: Box<dyn Clock>,
    store: Option<PartStore>,
    part: Option<Part>,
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
            part: None,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.lifecycle.snapshot(self.clock.now())
    }

    pub fn start(&mut self, directory: &Path) -> io::Result<()> {
        if self.lifecycle.phase() != Phase::Idle {
            return Err(io::Error::other("Recording has already started"));
        }
        self.transition(Event::Start)?;
        let result = PartStore::create(directory);
        self.store = Some(self.finish_or_fail(result)?);
        self.open_part()
    }

    /// Repairs an unfinished recording without opening devices. The caller may
    /// resume into a new part or stop to finalize only the recovered audio.
    pub fn recover(&mut self, directory: &Path) -> io::Result<RecordingArtifacts> {
        if self.lifecycle.phase() != Phase::Idle {
            return Err(io::Error::other("Recording has already started"));
        }
        self.transition(Event::Recover)?;
        let result = PartStore::recover(directory);
        let (store, artifacts) = self.finish_or_fail(result)?;
        self.store = Some(store);
        self.lifecycle.seed_elapsed(
            artifacts
                .duration(Channel::Microphone)
                .max(artifacts.duration(Channel::SystemAudio)),
        );
        Ok(artifacts)
    }

    pub fn poll(&mut self) -> io::Result<Snapshot> {
        if self.lifecycle.phase() == Phase::Recording {
            let result = self.pump(false);
            if self.finish_or_fail(result)? {
                self.device_changed()?;
            }
        }
        Ok(self.snapshot())
    }

    pub fn pause(&mut self) -> io::Result<()> {
        self.transition(Event::Pause)?;
        self.seal_part()
    }

    pub fn resume(&mut self) -> io::Result<()> {
        match self.lifecycle.phase() {
            Phase::Paused => self.transition(Event::Start)?,
            Phase::Recovering => {}
            _ => return Err(io::Error::other("Recording is not paused or recovering")),
        }
        self.open_part()
    }

    /// Rebinds both sources and rotates both tracks together. If devices are
    /// unavailable, the recording stays recoverable and may be resumed or stopped.
    pub fn device_changed(&mut self) -> io::Result<()> {
        if self.lifecycle.phase() != Phase::Recording {
            return Err(io::Error::other("Recording is not active"));
        }
        self.transition(Event::Recover)?;
        self.seal_part()?;
        self.open_part()
    }

    pub fn stop(&mut self) -> io::Result<RecordingArtifacts> {
        self.transition(Event::Stop)?;
        self.seal_part()?;
        let result = self.store.as_ref().expect("No recording store").finish();
        let artifacts = self.finish_or_fail(result)?;
        self.transition(Event::Finish)?;
        Ok(artifacts)
    }

    fn open_part(&mut self) -> io::Result<()> {
        let start = self
            .microphone
            .start()
            .and_then(|()| self.system_audio.as_mut().map_or(Ok(()), |s| s.start()));
        if let Err(error) = start {
            self.stop_sources();
            return if self.lifecycle.phase() == Phase::Recovering {
                Err(error)
            } else {
                self.finish_or_fail(Err(error))
            };
        }
        let result = self
            .store
            .as_ref()
            .expect("No recording store")
            .new_part(self.system_audio.is_some());
        self.part = Some(self.finish_or_fail(result)?);
        self.transition(Event::Open)
    }

    fn seal_part(&mut self) -> io::Result<()> {
        self.stop_sources();
        if self.part.is_some() {
            let result = self.pump(true);
            self.finish_or_fail(result)?;
            let result = self.part.take().expect("No open part").close();
            self.finish_or_fail(result)?;
        }
        Ok(())
    }

    fn pump(&mut self, stopped: bool) -> io::Result<bool> {
        let part = self.part.as_mut().expect("No open part");
        let mic = drain(self.microphone.as_mut(), part, Channel::Microphone, stopped)?;
        let system = if let Some(system) = &mut self.system_audio {
            drain(system.as_mut(), part, Channel::SystemAudio, stopped)?
        } else {
            false
        };
        Ok(mic || system)
    }

    fn transition(&mut self, event: Event) -> io::Result<()> {
        self.lifecycle.apply(event, self.clock.now())
    }

    fn finish_or_fail<T>(&mut self, result: io::Result<T>) -> io::Result<T> {
        result.inspect_err(|_| {
            self.stop_sources();
            self.part.take();
            self.transition(Event::Fail)
                .expect("Failure outside a recording");
        })
    }

    fn stop_sources(&mut self) {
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

fn drain(
    source: &mut dyn AudioSource,
    part: &mut Part,
    channel: Channel,
    stopped: bool,
) -> io::Result<bool> {
    let mut changed = false;
    let limit = if stopped {
        usize::MAX
    } else {
        POLL_PACKETS_PER_CHANNEL
    };
    for _ in 0..limit {
        match source.try_read()? {
            Some(SourceEvent::Pcm(packet)) => part.write(channel, packet)?,
            Some(SourceEvent::DeviceChanged) => {
                changed = true;
                if !stopped {
                    break;
                }
            }
            None => break,
        }
    }
    Ok(changed)
}
