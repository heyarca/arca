use objc2::rc::Retained;
use objc2_core_audio::*;
use objc2_foundation::NSString;
use std::io;
use std::mem::size_of;
use std::ptr::{self, NonNull};

#[derive(Eq, PartialEq)]
pub(super) struct OutputRoute {
    default: AudioObjectID,
    pub anchor: AudioObjectID,
    /// What the person hears through, and the clock of the tap, which is another device when the
    /// first one also has a microphone. A headset whose microphone starts drops its output to a
    /// lower rate, and a tap opened before that would go on under the old one.
    rates: [u64; 2],
}

impl OutputRoute {
    pub(super) fn read() -> io::Result<Self> {
        let default = read_default(kAudioHardwarePropertyDefaultOutputDevice)
            .or_else(|_| read_default(kAudioHardwarePropertyDefaultSystemOutputDevice))?;
        let transport = transport(default)?;
        let anchor = if output_only(default) {
            Some(default)
        } else if transport == kAudioDeviceTransportTypeAggregate {
            device_list(default, kAudioAggregateDevicePropertyActiveSubDeviceList)?
                .into_iter()
                .find(|&device| output_only(device))
        } else {
            None
        };
        // A duplex subdevice can put microphone input in the aggregate's input list.
        // Use an output-only clock anchor instead; the global tap still follows system audio.
        let anchor = match anchor {
            Some(anchor) => Some(anchor),
            None => device_list(
                kAudioObjectSystemObject as AudioObjectID,
                kAudioHardwarePropertyDevices,
            )?
            .into_iter()
            .find(|&device| transport_of_builtin(device) && output_only(device)),
        }
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "No output-only clock device for the system tap",
            )
        })?;
        Ok(Self {
            default,
            anchor,
            // Only the clock has to have one.
            rates: [rate(default).unwrap_or_default(), rate(anchor)?],
        })
    }
}

fn rate(device: AudioObjectID) -> io::Result<u64> {
    let mut rate = 0f64;
    property(device, kAudioDevicePropertyNominalSampleRate, &mut rate)?;
    Ok(rate.to_bits())
}

/// The microphone macOS would use now. A Mac without one answers with an unknown object, which
/// must not be mistaken for a device.
pub(super) fn default_input() -> io::Result<AudioObjectID> {
    read_default(kAudioHardwarePropertyDefaultInputDevice)
}

/// Whether another app holds this device for itself.
pub(super) fn taken(device: AudioObjectID) -> bool {
    let mut owner: libc::pid_t = -1;
    property(device, kAudioDevicePropertyHogMode, &mut owner).is_ok()
        && owner != -1
        && owner != std::process::id() as libc::pid_t
}

/// Whether another process has an output running. It may still be playing silence.
pub(super) fn another_app_plays() -> bool {
    let processes = device_list(
        kAudioObjectSystemObject as AudioObjectID,
        kAudioHardwarePropertyProcessObjectList,
    );
    processes.unwrap_or_default().into_iter().any(|process| {
        let (mut running, mut pid) = (0u32, -1 as libc::pid_t);
        property(process, kAudioProcessPropertyIsRunningOutput, &mut running).is_ok()
            && running == 1
            && property(process, kAudioProcessPropertyPID, &mut pid).is_ok()
            && pid != std::process::id() as libc::pid_t
    })
}

fn transport_of_builtin(device: AudioObjectID) -> bool {
    transport(device).is_ok_and(|t| t == kAudioDeviceTransportTypeBuiltIn)
}

fn output_only(device: AudioObjectID) -> bool {
    transport(device).is_ok_and(|t| t != kAudioDeviceTransportTypeAggregate)
        && stream_bytes(device, kAudioObjectPropertyScopeOutput).is_ok_and(|size| size > 0)
        && stream_bytes(device, kAudioObjectPropertyScopeInput).is_ok_and(|size| size == 0)
}

fn stream_bytes(device: AudioObjectID, scope: AudioObjectPropertyScope) -> io::Result<u32> {
    property_size(
        device,
        &AudioObjectPropertyAddress {
            mSelector: kAudioDevicePropertyStreams,
            mScope: scope,
            mElement: kAudioObjectPropertyElementMain,
        },
    )
}

fn read_default(selector: AudioObjectPropertySelector) -> io::Result<AudioObjectID> {
    let mut id = kAudioObjectUnknown;
    property(kAudioObjectSystemObject as AudioObjectID, selector, &mut id)?;
    if id == kAudioObjectUnknown {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "No default audio device",
        ));
    }
    Ok(id)
}

fn transport(device: AudioObjectID) -> io::Result<u32> {
    let mut result = 0;
    property(device, kAudioDevicePropertyTransportType, &mut result)?;
    Ok(result)
}

pub(super) fn device_uid(device: AudioObjectID) -> io::Result<Retained<NSString>> {
    let mut string = ptr::null_mut::<NSString>();
    property(device, kAudioDevicePropertyDeviceUID, &mut string)?;
    // The device UID property returns a retained toll-free bridged CFString.
    unsafe { Retained::from_raw(string) }
        .ok_or_else(|| io::Error::other("Output device did not return a UID"))
}

fn device_list(
    device: AudioObjectID,
    selector: AudioObjectPropertySelector,
) -> io::Result<Vec<AudioObjectID>> {
    let address = global_property(selector);
    let mut bytes = property_size(device, &address)?;
    let mut result = vec![0; bytes as usize / size_of::<AudioObjectID>()];
    if bytes == 0 {
        return Ok(result);
    }
    if !bytes.is_multiple_of(size_of::<AudioObjectID>() as u32) {
        return Err(io::Error::other("Invalid Core Audio device list size"));
    }
    // The vector provides storage for the size returned by the property query.
    status("Read audio device list", unsafe {
        AudioObjectGetPropertyData(
            device,
            NonNull::from(&address),
            0,
            ptr::null(),
            NonNull::from(&mut bytes),
            NonNull::new(result.as_mut_ptr()).unwrap().cast(),
        )
    })?;
    result.truncate(bytes as usize / size_of::<AudioObjectID>());
    Ok(result)
}

fn property_size(device: AudioObjectID, address: &AudioObjectPropertyAddress) -> io::Result<u32> {
    let mut bytes = 0;
    // Core Audio writes the size through the out pointer.
    status("Read audio property size", unsafe {
        AudioObjectGetPropertyDataSize(
            device,
            NonNull::from(address),
            0,
            ptr::null(),
            NonNull::from(&mut bytes),
        )
    })?;
    Ok(bytes)
}

pub(super) fn property<T>(
    device: AudioObjectID,
    selector: AudioObjectPropertySelector,
    out: &mut T,
) -> io::Result<()> {
    let address = global_property(selector);
    let mut size = size_of::<T>() as u32;
    // Each caller initializes storage with the ABI type appropriate to the selector.
    status("Read audio property", unsafe {
        AudioObjectGetPropertyData(
            device,
            NonNull::from(&address),
            0,
            ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(out).cast(),
        )
    })?;
    if size != size_of::<T>() as u32 {
        return Err(io::Error::other("Unexpected Core Audio property size"));
    }
    Ok(())
}

fn global_property(selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    }
}

pub(super) fn status(operation: &str, status: i32) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{operation} failed (OSStatus {status})"
        )))
    }
}
