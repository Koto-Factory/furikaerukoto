//! Lists the audio devices `PipeWire` offers (ADR 0021), through `GStreamer`'s
//! device provider from `gst-plugin-pipewire`, the package `pipewiresrc`
//! comes from.

use std::sync::mpsc;
use std::time::Duration;

use furikaerukoto_core::audio_plan::{AudioDevice, Direction};

use crate::gst;
use crate::gst::prelude::*;

/// How long [`list`] may take in the daemon. It took 3 ms on the dev system;
/// a sound server that hangs must not hold up the start for long.
pub const TIMEOUT: Duration = Duration::from_secs(2);

/// The audio devices there are now. `None` if they can't be listed within
/// `timeout`; empty also if no `PipeWire` runs.
#[must_use]
pub fn list(timeout: Duration) -> Option<Vec<AudioDevice>> {
    within(timeout, probe).flatten()
}

/// `f`'s result if it comes within `timeout`. Its thread is left behind
/// otherwise.
fn within<T: Send + 'static>(
    timeout: Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(timeout).ok()
}

fn probe() -> Option<Vec<AudioDevice>> {
    crate::init().ok()?;
    let provider = gst::DeviceProviderFactory::find("pipewiredeviceprovider")?.get()?;
    // Returns once PipeWire has listed everything it has.
    provider.start().ok()?;
    let devices = provider.devices();
    provider.stop();
    Some(
        devices
            .iter()
            .filter_map(|d| {
                device(
                    &d.device_class(),
                    &d.display_name(),
                    d.properties().as_deref(),
                )
            })
            .collect(),
    )
}

/// The device described by a `PipeWire` node's class, name and properties;
/// `None` if it isn't one (application streams, cameras).
fn device(class: &str, name: &str, properties: Option<&gst::StructureRef>) -> Option<AudioDevice> {
    let direction = if class.starts_with("Audio/Sink") {
        Direction::Output
    } else if class.starts_with("Audio/Source") {
        Direction::Input
    } else {
        return None;
    };
    let text = |key: &str| properties.and_then(|p| p.get::<String>(key).ok());
    Some(AudioDevice {
        direction,
        name: name.to_owned(),
        is_default: properties.is_some_and(|p| p.get("is-default") == Ok(true)),
        // While a headset plays in high quality, its microphone is a
        // WirePlumber loopback node without `device.api`; recording that one
        // is what switches the profile.
        bluetooth: text("device.api").as_deref() == Some("bluez5")
            || properties.is_some_and(|p| p.has_field("bluez5.loopback"))
            || text("node.name").is_some_and(|n| n.starts_with("bluez_")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(class: &str, properties: &str) -> Option<AudioDevice> {
        crate::init().unwrap();
        let s: gst::Structure = format!("p, {properties}").parse().unwrap();
        device(class, "Name", Some(&s))
    }

    #[test]
    fn sinks_and_sources_are_devices_streams_are_not() {
        let direction = |class| found(class, "x=1").map(|d| d.direction);
        assert_eq!(direction("Audio/Sink"), Some(Direction::Output));
        assert_eq!(direction("Audio/Source"), Some(Direction::Input));
        assert_eq!(direction("Audio/Source/Virtual"), Some(Direction::Input));
        assert_eq!(direction("Stream/Input/Audio"), None);
        assert_eq!(direction("Video/Source"), None);
    }

    #[test]
    fn default_flag_is_read() {
        let default = |p| found("Audio/Source", p).unwrap().is_default;
        assert!(default("is-default=(boolean)true"));
        assert!(!default("is-default=(boolean)false"));
        assert!(!default("x=1"));
    }

    #[test]
    fn bluetooth_is_recognised_in_every_form() {
        let bluetooth = |p| found("Audio/Source", p).unwrap().bluetooth;
        assert!(bluetooth("device.api=(string)bluez5"));
        // WirePlumber's loopback source has no device.api.
        assert!(bluetooth(
            "node.name=(string)\"bluez_input.00:11:22:33:44:55\""
        ));
        assert!(bluetooth(
            "node.name=(string)x, bluez5.loopback=(string)true"
        ));
        assert!(!bluetooth(
            "device.api=(string)alsa, node.name=(string)alsa_input.usb"
        ));
    }

    #[test]
    fn device_without_properties() {
        let d = device("Audio/Sink", "Name", None).unwrap();
        assert!(!d.is_default && !d.bluetooth);
        assert_eq!(d.name, "Name");
    }

    #[test]
    fn a_probe_that_hangs_is_given_up() {
        let slow = || std::thread::sleep(Duration::from_secs(60));
        assert_eq!(within(Duration::from_millis(50), slow), None);
        assert_eq!(within(Duration::from_secs(5), || 7), Some(7));
    }

    /// `cargo test -- --ignored`: prints what the running `PipeWire` has.
    #[test]
    #[ignore = "needs PipeWire"]
    fn lists_real_devices() {
        let started = std::time::Instant::now();
        println!("{:#?} in {:?}", list(TIMEOUT), started.elapsed());
    }
}
