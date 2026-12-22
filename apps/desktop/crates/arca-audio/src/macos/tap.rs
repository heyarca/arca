use super::routing::{OutputRoute, device_uid, property, status};
use super::{LOST, PacketQueue, PacketWriter, ROUTE_CHECK_INTERVAL};
use crate::{AudioSource, CaptureGate, PcmPacket, SourceEvent, SystemAudioSource};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_core_audio::*;
use objc2_core_audio_types::*;
use objc2_core_foundation::CFDictionary;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUUID};
use std::ffi::CStr;
use std::io;
use std::mem::size_of;
use std::ptr::{self, NonNull};
use std::slice;
use std::time::Instant;

#[derive(Default)]
pub struct CoreAudioSystemAudio {
    running: Option<(Tap, OutputRoute, Instant)>,
    queue: Option<PacketQueue>,
}

impl AudioSource for CoreAudioSystemAudio {
    fn prepare(&mut self, gate: CaptureGate) -> io::Result<()> {
        if self.running.is_some() {
            return Err(io::Error::other("System audio is already running"));
        }
        let route = OutputRoute::read()?;
        let anchor = device_uid(route.anchor)?;
        let (queue, writer) = PacketQueue::new(gate);
        self.running = Some((Tap::prepare(&anchor, writer)?, route, Instant::now()));
        self.queue = Some(queue);
        Ok(())
    }

    fn start(&mut self) -> io::Result<()> {
        let (tap, _, checked) = self
            .running
            .as_mut()
            .ok_or_else(|| io::Error::other("System audio is not prepared"))?;
        tap.start()?;
        *checked = Instant::now();
        Ok(())
    }

    fn try_read(&mut self) -> io::Result<Option<SourceEvent>> {
        if let Some((_, route, last_checked)) = &mut self.running
            && last_checked.elapsed() >= ROUTE_CHECK_INTERVAL
        {
            *last_checked = Instant::now();
            if !OutputRoute::read().is_ok_and(|current| current == *route) {
                return Ok(Some(SourceEvent::DeviceChanged));
            }
        }
        self.queue.as_ref().map_or(Ok(None), PacketQueue::read)
    }

    fn stop(&mut self) {
        self.running.take();
    }
}

impl SystemAudioSource for CoreAudioSystemAudio {}

struct Tap {
    id: AudioObjectID,
    aggregate: AudioObjectID,
    proc_id: AudioDeviceIOProcID,
    running: bool,
}

impl Tap {
    fn prepare(anchor: &NSString, writer: PacketWriter) -> io::Result<Self> {
        let mut tap = Self {
            id: kAudioObjectUnknown,
            aggregate: kAudioObjectUnknown,
            proc_id: None,
            running: false,
        };
        let uuid = NSUUID::UUID();
        // The stereo-global initializer selects the tap scope. Do not change exclusivity.
        let description = unsafe {
            let description = CATapDescription::initStereoGlobalTapButExcludeProcesses(
                CATapDescription::alloc(),
                &NSArray::new(),
            );
            description.setUUID(&uuid);
            description.setName(&NSString::from_str("Arca System Tap"));
            description.setPrivate(true);
            description.setMuteBehavior(CATapMuteBehavior::Unmuted);
            description
        };
        // The description and output slot remain live for the call.
        status("Create system audio tap", unsafe {
            AudioHardwareCreateProcessTap(Some(&description), &mut tap.id)
        })?;
        let mut stream = AudioStreamBasicDescription {
            mSampleRate: 0.0,
            mFormatID: 0,
            mFormatFlags: 0,
            mBytesPerPacket: 0,
            mFramesPerPacket: 0,
            mBytesPerFrame: 0,
            mChannelsPerFrame: 0,
            mBitsPerChannel: 0,
            mReserved: 0,
        };
        property(tap.id, kAudioTapPropertyFormat, &mut stream)?;
        let sample_rate = tap_rate(stream)?;
        let args = aggregate_description(anchor, &uuid.UUIDString());
        let cf_args: &CFDictionary<NSString, AnyObject> = args.as_ref();
        // The arguments contain only CF-compatible values in the aggregate's documented schema.
        status("Create tap aggregate", unsafe {
            AudioHardwareCreateAggregateDevice(
                cf_args.as_opaque(),
                NonNull::from(&mut tap.aggregate),
            )
        })?;
        let queue = DispatchQueue::new("com.thezone.arca.desktop.systemtap", None);
        let block = RcBlock::new(move |_, input: NonNull<AudioBufferList>, _, _, _| {
            if !writer.accepting() {
                return;
            }
            // The Core Audio input list and its sample pointers are valid only during this callback.
            match unsafe { stereo_samples(input) } {
                Ok(samples) if !samples.is_empty() => writer.write(PcmPacket {
                    sample_rate,
                    channels: 2,
                    samples,
                }),
                Ok(_) => {}
                Err(()) => writer.interrupt(LOST),
            }
        });
        // Core Audio retains the queue and the copied block until the IOProc is destroyed.
        status("Register tap IOProc", unsafe {
            AudioDeviceCreateIOProcIDWithBlock(
                NonNull::from(&mut tap.proc_id),
                tap.aggregate,
                Some(&queue),
                RcBlock::as_ptr(&block),
            )
        })?;
        Ok(tap)
    }

    fn start(&mut self) -> io::Result<()> {
        status("Start tap aggregate", unsafe {
            AudioDeviceStart(self.aggregate, self.proc_id)
        })?;
        self.running = true;
        Ok(())
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // The IOProc must be stopped and destroyed before releasing its devices.
        unsafe {
            if self.running {
                AudioDeviceStop(self.aggregate, self.proc_id);
            }
            if self.proc_id.is_some() {
                AudioDeviceDestroyIOProcID(self.aggregate, self.proc_id);
            }
            if self.aggregate != kAudioObjectUnknown {
                AudioHardwareDestroyAggregateDevice(self.aggregate);
            }
            if self.id != kAudioObjectUnknown {
                AudioHardwareDestroyProcessTap(self.id);
            }
        }
    }
}

fn aggregate_description(
    anchor: &NSString,
    tap: &NSString,
) -> Retained<NSDictionary<NSString, AnyObject>> {
    fn dictionary(fields: &[(&CStr, &AnyObject)]) -> Retained<NSDictionary<NSString, AnyObject>> {
        let keys = fields
            .iter()
            .map(|(key, _)| NSString::from_str(key.to_str().expect("Core Audio keys are ASCII")))
            .collect::<Vec<_>>();
        let values = fields.iter().map(|(_, value)| *value).collect::<Vec<_>>();
        NSDictionary::from_slices::<NSString>(
            &keys.iter().map(|key| key.as_ref()).collect::<Vec<_>>(),
            &values,
        )
    }
    let yes = NSNumber::numberWithBool(true);
    let no = NSNumber::numberWithBool(false);
    let subdevices =
        NSArray::from_retained_slice(&[dictionary(&[(kAudioSubDeviceUIDKey, anchor)])]);
    let taps = NSArray::from_retained_slice(&[dictionary(&[
        (kAudioSubTapUIDKey, tap),
        (kAudioSubTapDriftCompensationKey, &yes),
    ])]);
    dictionary(&[
        (
            kAudioAggregateDeviceNameKey,
            &NSString::from_str("Arca Tap"),
        ),
        (kAudioAggregateDeviceUIDKey, &NSUUID::UUID().UUIDString()),
        (kAudioAggregateDeviceMainSubDeviceKey, anchor),
        (kAudioAggregateDeviceIsPrivateKey, &yes),
        (kAudioAggregateDeviceIsStackedKey, &no),
        // Never kAudioAggregateDeviceTapAutoStartKey. A tap that waits for the first sound delivers
        // nothing on a quiet Mac, and until then microphones cannot start in any app.
        (kAudioAggregateDeviceSubDeviceListKey, &subdevices),
        (kAudioAggregateDeviceTapListKey, &taps),
    ])
}

fn tap_rate(stream: AudioStreamBasicDescription) -> io::Result<u32> {
    let native_flags = kAudioFormatFlagIsFloat | kAudioFormatFlagsNativeEndian;
    if stream.mFormatID != kAudioFormatLinearPCM
        || stream.mFormatFlags & (kAudioFormatFlagIsFloat | kAudioFormatFlagIsBigEndian)
            != native_flags
        || stream.mBitsPerChannel != 32
        || stream.mChannelsPerFrame != 2
        || stream.mSampleRate < 1.0
        || stream.mSampleRate > f64::from(u32::MAX)
        || stream.mSampleRate.fract() != 0.0
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Expected stereo float PCM from the system tap",
        ));
    }
    Ok(stream.mSampleRate as u32)
}

unsafe fn stereo_samples(input: NonNull<AudioBufferList>) -> Result<Vec<f32>, ()> {
    let input = input.as_ptr();
    // Core Audio supplies a variable-length array at mBuffers. Refuse any extra streams.
    let count = unsafe { (*input).mNumberBuffers };
    if count == 0 {
        return Ok(Vec::new());
    }
    if count > 2 {
        return Err(());
    }
    let buffers = unsafe {
        slice::from_raw_parts(
            ptr::addr_of!((*input).mBuffers).cast::<AudioBuffer>(),
            count as usize,
        )
    };
    match buffers {
        [stereo] if stereo.mNumberChannels == 2 => {
            let samples = unsafe { float_buffer(stereo) }?;
            if !samples.len().is_multiple_of(2) {
                return Err(());
            }
            Ok(samples.to_vec())
        }
        [left, right] if left.mNumberChannels == 1 && right.mNumberChannels == 1 => {
            let left = unsafe { float_buffer(left) }?;
            let right = unsafe { float_buffer(right) }?;
            if left.len() != right.len() {
                return Err(());
            }
            Ok(left
                .iter()
                .zip(right)
                .flat_map(|(&left, &right)| [left, right])
                .collect())
        }
        _ => Err(()),
    }
}

unsafe fn float_buffer(buffer: &AudioBuffer) -> Result<&[f32], ()> {
    let ptr = buffer.mData.cast::<f32>();
    let size = buffer.mDataByteSize as usize;
    if ptr.is_null() || size == 0 {
        return Ok(&[]);
    }
    if !ptr.is_aligned() || !size.is_multiple_of(size_of::<f32>()) {
        return Err(());
    }
    // The tap format was checked before registering the callback.
    Ok(unsafe { slice::from_raw_parts(ptr, size / size_of::<f32>()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_aggregate_never_waits_for_another_app_to_play() {
        let id = NSString::from_str("synthetic");
        let description = aggregate_description(&id, &id);
        let value =
            |key: &CStr| description.objectForKey(&NSString::from_str(key.to_str().unwrap()));
        assert!(value(kAudioAggregateDeviceTapListKey).is_some());
        assert!(value(kAudioAggregateDeviceTapAutoStartKey).is_none());
    }
}
