//! macOS Bluetooth headset output guard for AirPods Mode (#1991).
//!
//! When an iPhone plays audio through AirPods while macOS opens the AirPods
//! microphone, macOS may capture only zero samples. Opening a silent output
//! stream on the same Bluetooth headset's output device moves the headset
//! connection back to this Mac for the duration of the recording.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use objc2_core_audio::{
    kAudioDevicePropertyDeviceUID, kAudioDevicePropertyRelatedDevices, kAudioDevicePropertyStreams,
    kAudioDevicePropertyTransportType, kAudioDeviceTransportTypeBluetooth,
    kAudioDeviceTransportTypeBluetoothLE, kAudioHardwarePropertyDevices,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyName, kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyScopeInput, kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject,
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID,
    AudioObjectPropertyAddress, AudioObjectPropertyScope, AudioObjectPropertySelector,
};
use objc2_core_foundation::{CFRetained, CFString};
use std::{
    ffi::c_void,
    ptr::{null, NonNull},
    time::Instant,
};

/// Starts a silent output stream on the Bluetooth output device paired with
/// `input_device_name`, returning the stream guard if active.
pub fn start_silent_headset_stream(input_device_name: &str) -> Option<cpal::Stream> {
    let output_name = bluetooth_output_name(input_device_name)?;
    let host = crate::audio_toolkit::get_cpal_host();
    let device = host
        .output_devices()
        .ok()?
        .find(|d| d.name().ok().as_deref() == Some(output_name.as_str()))?;

    let started = Instant::now();
    match start_silent_output(&device) {
        Ok(stream) => {
            log::info!(
                "[AirPodsMode] Holding Bluetooth headset via silent output on '{}' (started in {:?})",
                output_name,
                started.elapsed()
            );
            Some(stream)
        }
        Err(e) => {
            log::warn!(
                "[AirPodsMode] Cannot open silent output on '{}': {}",
                output_name,
                e
            );
            None
        }
    }
}

fn start_silent_output(device: &cpal::Device) -> Result<cpal::Stream, String> {
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let format = config.sample_format();
    let stream_config: cpal::StreamConfig = config.into();
    let err_fn = |err| log::warn!("[AirPodsMode] Silent output stream error: {err}");

    let stream = match format {
        cpal::SampleFormat::F32 => device.build_output_stream(
            &stream_config,
            move |data: &mut [f32], _| data.fill(0.0),
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_output_stream(
            &stream_config,
            move |data: &mut [i16], _| data.fill(0),
            err_fn,
            None,
        ),
        cpal::SampleFormat::U16 => device.build_output_stream(
            &stream_config,
            move |data: &mut [u16], _| data.fill(u16::MAX / 2),
            err_fn,
            None,
        ),
        other => return Err(format!("Unsupported output sample format: {other:?}")),
    }
    .map_err(|e| e.to_string())?;

    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn bluetooth_output_name(input_name: &str) -> Option<String> {
    let all_devices = devices();
    let input = all_devices.iter().copied().find(|&d| {
        !ids(
            d,
            kAudioDevicePropertyStreams,
            kAudioObjectPropertyScopeInput,
        )
        .is_empty()
            && device_name(d).as_deref() == Some(input_name)
    })?;

    if !is_bluetooth(input) {
        return None;
    }

    let has_output = |d: AudioObjectID| {
        d != input
            && is_bluetooth(d)
            && !ids(
                d,
                kAudioDevicePropertyStreams,
                kAudioObjectPropertyScopeOutput,
            )
            .is_empty()
    };

    // Prefer CoreAudio's documented related-devices link.
    let related = ids(
        input,
        kAudioDevicePropertyRelatedDevices,
        kAudioObjectPropertyScopeGlobal,
    );
    if let Some(output) = related.iter().copied().find(|&d| has_output(d)) {
        return device_name(output);
    }

    // Fallback: match the Bluetooth MAC prefix before ":input" / ":output".
    let input_uid = uid(input)?;
    let (address, _) = input_uid.rsplit_once(':')?;
    let output = all_devices.iter().copied().find(|&d| {
        has_output(d)
            && uid(d)
                .as_deref()
                .and_then(|u| u.rsplit_once(':'))
                .is_some_and(|(a, _)| a == address)
    })?;
    device_name(output)
}

fn is_bluetooth(device: AudioObjectID) -> bool {
    scalar(device, kAudioDevicePropertyTransportType).is_some_and(|t| {
        t == kAudioDeviceTransportTypeBluetooth || t == kAudioDeviceTransportTypeBluetoothLE
    })
}

fn address(
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    }
}

fn devices() -> Vec<AudioObjectID> {
    ids(
        kAudioObjectSystemObject as AudioObjectID,
        kAudioHardwarePropertyDevices,
        kAudioObjectPropertyScopeGlobal,
    )
}

fn ids(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Vec<AudioObjectID> {
    let address = address(selector, scope);
    let mut size = 0u32;
    let status = unsafe {
        AudioObjectGetPropertyDataSize(
            object,
            NonNull::from(&address),
            0,
            null(),
            NonNull::from(&mut size),
        )
    };
    if status != 0 || size == 0 {
        return Vec::new();
    }
    let mut out = vec![0 as AudioObjectID; size as usize / size_of::<AudioObjectID>()];
    let mut size = (out.len() * size_of::<AudioObjectID>()) as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::new(out.as_mut_ptr()).unwrap().cast::<c_void>(),
        )
    };
    if status != 0 {
        return Vec::new();
    }
    out.truncate(size as usize / size_of::<AudioObjectID>());
    out
}

fn scalar(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Option<u32> {
    let address = address(selector, kAudioObjectPropertyScopeGlobal);
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    (status == 0 && size == size_of::<u32>() as u32).then_some(value)
}

fn cfstring_property(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
) -> Option<String> {
    let address = address(selector, kAudioObjectPropertyScopeGlobal);
    let mut prop: *mut CFString = std::ptr::null_mut();
    let mut size = size_of::<*mut CFString>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(&mut prop).cast(),
        )
    };
    if status != 0 {
        return None;
    }
    let prop = NonNull::new(prop)?;
    Some(unsafe { CFRetained::from_raw(prop) }.to_string())
}

fn uid(device: AudioObjectID) -> Option<String> {
    cfstring_property(device, kAudioDevicePropertyDeviceUID)
}

fn device_name(device: AudioObjectID) -> Option<String> {
    cfstring_property(device, kAudioObjectPropertyName)
}
