//! Which audio tracks a start records, given the configuration and the
//! devices that exist (ADR 0021). Finding the devices is the caller's job.

use crate::config::AudioConfig;

/// What an audio device does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Plays sound; its monitor is the "System" track.
    Output,
    /// Records sound.
    Input,
}

/// An audio device as the system lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    /// Output or input.
    pub direction: Direction,
    /// Name for the log.
    pub name: String,
    /// Whether it is the default of its direction.
    pub is_default: bool,
    /// Whether it is a Bluetooth device.
    pub bluetooth: bool,
}

/// The sources to record and what to log about the ones left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioPlan {
    /// The configuration with every source switched off that can't or
    /// shouldn't be recorded now.
    pub audio: AudioConfig,
    /// The microphone was left out because it is a Bluetooth one.
    pub bluetooth_left_out: bool,
    /// One line for each decision the user may wonder about.
    pub notes: Vec<String>,
}

/// Decides which of the sources `config` asks for are recorded.
///
/// `devices` is `None` if they could not be listed. An empty list counts
/// the same: a sound server that has not finished starting looks just like
/// a machine without devices. The configured sources are then tried anyway;
/// one that fails costs only its own track.
#[must_use]
pub fn plan(config: AudioConfig, devices: Option<&[AudioDevice]>) -> AudioPlan {
    let mut audio = config;
    let mut notes = Vec::new();
    let mut bluetooth_left_out = false;
    let Some(devices) = devices.filter(|d| !d.is_empty()) else {
        if config.system || config.microphone {
            notes.push("no audio devices could be listed; trying the default ones".to_owned());
        }
        return AudioPlan {
            audio,
            bluetooth_left_out,
            notes,
        };
    };
    if config.system && !devices.iter().any(|d| d.direction == Direction::Output) {
        audio.system = false;
        notes.push("no audio output found; recording without system audio".to_owned());
    }
    if config.microphone {
        let inputs = || devices.iter().filter(|d| d.direction == Direction::Input);
        let default_known = inputs().any(|d| d.is_default);
        // Without a known default, any input may turn out to be it.
        let bluetooth = inputs().find(|d| d.bluetooth && (d.is_default || !default_known));
        if inputs().next().is_none() {
            audio.microphone = false;
            notes.push("no microphone found; recording without it".to_owned());
        } else if let Some(d) = bluetooth.filter(|_| !config.bluetooth_microphone) {
            audio.microphone = false;
            bluetooth_left_out = true;
            let why = if default_known {
                format!(
                    "{} is a Bluetooth device, and using its microphone lowers its sound quality",
                    d.name
                )
            } else {
                format!(
                    "the default one is unknown and may be {}, a Bluetooth device, \
                     whose sound quality would drop",
                    d.name
                )
            };
            notes.push(format!(
                "not recording the microphone: {why} (audio.bluetooth_microphone = true records it)"
            ));
        }
    }
    AudioPlan {
        audio,
        bluetooth_left_out,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(direction: Direction, name: &str) -> AudioDevice {
        AudioDevice {
            direction,
            name: name.into(),
            is_default: false,
            bluetooth: false,
        }
    }

    fn speakers() -> AudioDevice {
        AudioDevice {
            is_default: true,
            ..device(Direction::Output, "Speakers")
        }
    }

    fn mic() -> AudioDevice {
        AudioDevice {
            is_default: true,
            ..device(Direction::Input, "USB mic")
        }
    }

    fn headset() -> AudioDevice {
        AudioDevice {
            bluetooth: true,
            ..mic_named("Headset")
        }
    }

    fn mic_named(name: &str) -> AudioDevice {
        AudioDevice {
            name: name.into(),
            ..mic()
        }
    }

    /// (system, microphone, notes) of the plan for the default config.
    fn planned(devices: &[AudioDevice]) -> (bool, bool, Vec<String>) {
        let p = plan(AudioConfig::default(), Some(devices));
        (p.audio.system, p.audio.microphone, p.notes)
    }

    #[test]
    fn both_devices_present_records_both() {
        assert_eq!(planned(&[speakers(), mic()]), (true, true, vec![]));
    }

    #[test]
    fn no_input_leaves_out_the_microphone() {
        let (system, microphone, notes) = planned(&[speakers()]);
        assert_eq!((system, microphone), (true, false));
        assert_eq!(notes, ["no microphone found; recording without it"]);
    }

    #[test]
    fn no_output_leaves_out_system_audio() {
        let (system, microphone, notes) = planned(&[mic()]);
        assert_eq!((system, microphone), (false, true));
        assert_eq!(
            notes,
            ["no audio output found; recording without system audio"]
        );
    }

    #[test]
    fn unknown_devices_try_everything_configured() {
        for devices in [None, Some(&[][..])] {
            let p = plan(AudioConfig::default(), devices);
            assert_eq!(p.audio, AudioConfig::default());
            assert_eq!(
                p.notes,
                ["no audio devices could be listed; trying the default ones"]
            );
        }
    }

    #[test]
    fn a_bluetooth_microphone_left_out_is_told_from_a_missing_one() {
        let left_out = |devices: &[AudioDevice]| {
            let plan = plan(AudioConfig::default(), Some(devices));
            assert!(!plan.audio.microphone);
            plan.bluetooth_left_out
        };
        let default_headset = AudioDevice {
            is_default: true,
            ..headset()
        };
        assert!(left_out(&[speakers(), default_headset]));
        assert!(!left_out(&[speakers()]));
        let with_mic = plan(AudioConfig::default(), Some(&[speakers(), mic()]));
        assert!(!with_mic.bluetooth_left_out);
    }

    #[test]
    fn default_bluetooth_microphone_is_not_recorded() {
        let (system, microphone, notes) = planned(&[speakers(), headset()]);
        assert_eq!((system, microphone), (true, false));
        assert_eq!(
            notes,
            [
                "not recording the microphone: Headset is a Bluetooth device, and using its \
              microphone lowers its sound quality (audio.bluetooth_microphone = true records it)"
            ]
        );
    }

    #[test]
    fn bluetooth_microphone_can_be_opted_in() {
        let config = AudioConfig {
            bluetooth_microphone: true,
            ..AudioConfig::default()
        };
        let p = plan(config, Some(&[speakers(), headset()]));
        assert_eq!((p.audio, p.notes), (config, vec![]));
    }

    #[test]
    fn other_bluetooth_devices_do_not_matter() {
        let other = AudioDevice {
            is_default: false,
            ..headset()
        };
        let output = AudioDevice {
            bluetooth: true,
            ..speakers()
        };
        assert_eq!(planned(&[output, other, mic()]), (true, true, vec![]));
    }

    #[test]
    fn without_a_known_default_any_bluetooth_microphone_counts() {
        let unknown = |d: AudioDevice| AudioDevice {
            is_default: false,
            ..d
        };
        let (_, microphone, notes) = planned(&[speakers(), unknown(mic()), unknown(headset())]);
        assert!(!microphone);
        assert_eq!(
            notes,
            [
                "not recording the microphone: the default one is unknown and may be Headset, \
                 a Bluetooth device, whose sound quality would drop \
                 (audio.bluetooth_microphone = true records it)"
            ]
        );
        let (_, microphone, _) = planned(&[speakers(), unknown(mic())]);
        assert!(microphone);
    }

    #[test]
    fn sources_that_are_off_stay_off_without_a_word() {
        let off = AudioConfig {
            system: false,
            microphone: false,
            bluetooth_microphone: false,
            ..AudioConfig::default()
        };
        for devices in [None, Some(&[][..]), Some(&[headset()][..])] {
            let p = plan(off, devices);
            assert_eq!((p.audio, p.notes), (off, vec![]));
        }
    }
}
