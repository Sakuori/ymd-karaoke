//! The microphones and the outputs of the computer. Asking for them opens none.

use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{Error, ErrorKind};
use serde::Serialize;

use crate::events::{Kind, Told, Why};

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub default: bool,
}

/// What a device is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Microphone,
    Output,
}

impl Side {
    fn default(self, host: &cpal::Host) -> Option<cpal::Device> {
        match self {
            Self::Microphone => host.default_input_device(),
            Self::Output => host.default_output_device(),
        }
    }

    fn has(self, device: &cpal::Device) -> bool {
        match self {
            Self::Microphone => device.supports_input(),
            Self::Output => device.supports_output(),
        }
    }

    /// Why it doesn't play any more if the device fails.
    pub fn why(self, error: &Error) -> Why {
        match (self, error.kind()) {
            (Self::Microphone, ErrorKind::PermissionDenied) => Why::Permission,
            (Self::Microphone, _) => Why::Microphone,
            (Self::Output, _) => Why::Output,
        }
    }
}

/// What a device that fails is for whoever runs the program.
pub fn told(why: Why) -> Told {
    let (kind, detail) = match why {
        Why::Permission => (Kind::Permission, "the microphone can't be used"),
        Why::Microphone => (Kind::Microphone, "the microphone does not open, or is gone"),
        Why::Output => (Kind::Output, "the output does not open, or is gone"),
        Why::Silence => (Kind::Silence, "there were no orders for too long"),
        Why::Asked | Why::Waiting => (Kind::Internal, "nobody asked for this"),
    };
    Told::new(kind, detail)
}

/// The names that Linux has for the same few cards. Only those that a person would choose.
fn shown(id: &str) -> bool {
    match id.strip_prefix("alsa:") {
        Some(name) => ["pipewire", "pulse", "sysdefault:"]
            .iter()
            .any(|known| name.starts_with(known)),
        None => true,
    }
}

pub fn list(side: Side) -> Result<Vec<Device>, Told> {
    let host = cpal::default_host();
    let failed = |e: Error| Told::new(Kind::Internal, format!("no devices: {:?}", e.kind()));
    let default = side.default(&host).and_then(|device| device.id().ok());
    let mut devices = Vec::new();
    for device in host.devices().map_err(failed)? {
        // One that is gone while asking is not there.
        let (Ok(id), Ok(description)) = (device.id(), device.description()) else {
            continue;
        };
        let default = Some(&id) == default.as_ref();
        let id = id.to_string();
        if (default || shown(&id)) && side.has(&device) {
            devices.push(Device {
                id,
                name: description.name().chars().take(200).collect(),
                default,
            });
        }
    }
    Ok(devices)
}

/// The device of an `id`, or the one that the system uses.
pub fn find(side: Side, id: Option<&str>) -> Result<cpal::Device, Why> {
    let host = cpal::default_host();
    let device = match id {
        None => side.default(&host),
        Some(id) => id.parse().ok().and_then(|id| host.device_by_id(&id)),
    };
    let missing = || side.why(&Error::from(ErrorKind::DeviceNotAvailable));
    device.filter(|device| side.has(device)).ok_or_else(missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_what_nobody_would_choose() {
        for id in [
            "wasapi:{0.0.1}",
            "alsa:pipewire",
            "alsa:sysdefault:CARD=PCH",
        ] {
            assert!(shown(id), "{id}");
        }
        for id in ["alsa:null", "alsa:surround51:CARD=PCH,DEV=0", "alsa:hw:0,0"] {
            assert!(!shown(id), "{id}");
        }
    }

    #[test]
    fn a_device_that_is_not_there_is_not_found() {
        for id in ["", "nothing", "wasapi:nothing", "alsa:nothing"] {
            let found = find(Side::Microphone, Some(id));
            assert_eq!(found.err(), Some(Why::Microphone));
            let found = find(Side::Output, Some(id));
            assert_eq!(found.err(), Some(Why::Output));
        }
    }

    #[test]
    fn a_microphone_without_permission_is_told_apart() {
        let denied = Error::from(ErrorKind::PermissionDenied);
        assert_eq!(Side::Microphone.why(&denied), Why::Permission);
        assert_eq!(Side::Output.why(&denied), Why::Output);
        let gone = Error::from(ErrorKind::DeviceNotAvailable);
        assert_eq!(Side::Microphone.why(&gone), Why::Microphone);
    }
}
