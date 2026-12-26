//! What the settings page says about saving by voice (ADRs 0024 and 0025):
//! what the switch does, each phrase with its model, and the look for newer
//! models. No Qt and no D-Bus here: [`crate::wake_bridge`] feeds it and
//! copies the views out.

use furikaerukoto_core::wake_phrase::{Listening, ModelState, OnDisk, Phrase, Version};

use crate::settings_view::Choice;

/// The model the daemon listens with (`WakePhraseModel` on D-Bus).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Loaded<'a> {
    /// [`Phrase::id`], perhaps one that only a newer daemon knows. Empty if
    /// it does not listen, or is too old to say.
    pub id: &'a str,
    /// Its version.
    pub version: &'a str,
}

impl<'a> Loaded<'a> {
    /// Reads ID and version, as in `hey_clip_that-0.0.1`.
    #[must_use]
    pub fn parse(name: &'a str) -> Self {
        let (id, version) = name.rsplit_once('-').unwrap_or(("", name));
        Self { id, version }
    }
}

/// What the switch and its note are made from.
#[derive(Debug, Clone, Copy)]
pub struct SwitchInput<'a> {
    /// `[wake_phrase] enabled`
    pub enabled: bool,
    /// `[wake_phrase] model`; `None` until the file was read.
    pub chosen: Option<Phrase>,
    /// Whether the microphone is recorded; only what is recorded is heard.
    pub microphone: bool,
    /// The daemon's `WakePhrase`; `None` if it is not running, or newer and
    /// in a state unknown here.
    pub listening: Option<Listening>,
    /// The daemon's `WakePhraseModel`.
    pub loaded: Loaded<'a>,
    /// The phrases with a usable model.
    pub ready: &'a [Phrase],
}

/// The switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchView {
    /// What it does now, or why it does nothing.
    pub status: String,
    /// It can be clicked.
    pub usable: bool,
    /// It can be turned on.
    pub can_turn_on: bool,
}

/// The switch for `input`.
#[must_use]
pub fn switch_view(input: SwitchInput<'_>) -> SwitchView {
    let ready = input.chosen.is_some_and(|c| input.ready.contains(&c));
    SwitchView {
        status: status(input, ready),
        // Can always be turned off, also without the model.
        usable: ready || input.enabled,
        can_turn_on: ready,
    }
}

/// `ready`: the chosen phrase has its model.
fn status(input: SwitchInput<'_>, ready: bool) -> String {
    let phrase = said(input.chosen);
    if !input.enabled {
        return if ready {
            format!("Say {phrase} while recording to save the whole replay, like the hotkey does.")
        } else if input.ready.is_empty() {
            "Say a phrase to save the whole replay. Download one below first.".into()
        } else {
            "Choose one of the downloaded phrases below first.".into()
        };
    }
    match input.listening {
        Some(Listening::Listening) => {
            let loaded = input.loaded.id;
            // An older daemon that still runs after an update names none.
            if loaded.is_empty() || input.chosen.map(Phrase::id) == Some(loaded) {
                format!("Listening. Say {phrase} to save the whole replay.")
            } else {
                let loaded = said(Phrase::from_id(loaded));
                format!("Listening for {loaded}. {phrase} is used once recording restarts.")
            }
        }
        Some(Listening::Off | Listening::NoModel) | None if !ready => format!(
            "Not listening: {phrase} is not downloaded. Download it below, or choose another phrase."
        ),
        Some(Listening::NoModel) => {
            "Not listening yet. Pause and resume recording to start.".into()
        }
        Some(Listening::NoMicrophone) if input.microphone => {
            "Not listening: no microphone is being recorded.".into()
        }
        Some(Listening::NoMicrophone) => "Not listening: the microphone is off, see above.".into(),
        Some(Listening::Bluetooth) => {
            "Not listening: your Bluetooth microphone is left out. Turn on “Bluetooth microphone” \
             above to use it."
                .into()
        }
        Some(Listening::Failed) => {
            "Not listening: detection failed. Pause and resume recording to try again.".into()
        }
        Some(Listening::Off) | None => {
            format!("Say {phrase} while recording to save the whole replay.")
        }
    }
}

/// `“hey jarvis”`; empty quotes for a phrase unknown here.
fn said(phrase: Option<Phrase>) -> String {
    format!("“{}”", phrase.map_or("", Phrase::words))
}

/// What the look for newer models is up to.
#[derive(Debug, Clone, Copy)]
pub struct UpdatesInput<'a> {
    /// GitHub is being asked.
    pub checking: bool,
    /// It has answered in this window.
    pub asked: bool,
    /// Why the last look failed; empty if it did not.
    pub failure: &'a str,
    /// The phrases with a usable model.
    pub ready: &'a [Phrase],
    /// The phrases with a newer model.
    pub updatable: &'a [Phrase],
}

/// The row "Updates".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatesView {
    /// What was found, or what the button does.
    pub note: &'static str,
    /// In place of the note if not empty.
    pub error: String,
}

/// The row "Updates" for `input`.
#[must_use]
pub fn updates_view(input: UpdatesInput<'_>) -> UpdatesView {
    let note = if input.checking {
        "Asking github.com for newer models…"
    } else if !input.asked {
        "Models get better over time. When you use one of ours, this page asks github.com for \
         newer ones. Everything runs on this computer; what your microphone hears never leaves it."
    } else if !input.updatable.is_empty() {
        "Checked: a newer model is available above."
    } else if ours_here(input.ready) {
        "Checked: your models are up to date."
    } else {
        "Checked: downloads get the newest version."
    };
    let error = if input.checking || input.failure.is_empty() {
        String::new()
    } else {
        format!("Could not look for newer models: {}", input.failure)
    };
    UpdatesView { note, error }
}

/// Whether one of our models is here, so that a newer one matters.
#[must_use]
pub fn ours_here(ready: &[Phrase]) -> bool {
    ready.iter().any(|phrase| phrase.ours())
}

/// Whether to look for the newest version before `phrase` is downloaded.
/// `asked`: GitHub has answered in this window.
#[must_use]
pub fn look_first(phrase: Phrase, asked: bool) -> bool {
    phrase.ours() && !asked
}

/// What the row of one phrase is made from.
#[derive(Debug, Clone, Copy)]
pub struct RowInput<'a> {
    /// The phrase.
    pub phrase: Phrase,
    /// Its model on this computer.
    pub on_disk: &'a OnDisk,
    /// Size of the model that can be downloaded, in bytes.
    pub size: u64,
    /// Why the last download failed, or the model cannot be removed; empty
    /// otherwise.
    pub failure: &'a str,
    /// A download waits for the answer which model is the newest.
    pub waiting: bool,
    /// The config file says this phrase.
    pub chosen: bool,
    /// Why the phrase could not be chosen; empty otherwise.
    pub choice_error: &'a str,
    /// The daemon's `WakePhraseModel`, perhaps of another phrase.
    pub loaded: Loaded<'a>,
}

/// The row of one phrase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowView {
    /// What is happening to the model.
    pub note: String,
    /// In place of the note if not empty: what went wrong.
    pub problem: String,
    /// The state in a word or two, next to the phrase; may be empty.
    pub badge: &'static str,
    /// The daemon listens for it.
    pub in_use: bool,
    /// It can be chosen.
    pub usable: bool,
    /// What can be done with the model: `download`, `cancel` or `remove`.
    pub actions: Vec<Choice>,
}

/// The row for `input`.
#[must_use]
pub fn row_view(input: RowInput<'_>) -> RowView {
    let state = input.on_disk.state();
    let ready = input.on_disk.installed().is_some();
    let in_use = input.loaded.id == input.phrase.id() && !input.loaded.version.is_empty();
    RowView {
        note: note(input, state, in_use),
        problem: problem(input, state),
        badge: badge(input, state, in_use),
        in_use,
        // Without its model it could not be heard.
        usable: ready || input.chosen,
        actions: actions(input, state, ready),
    }
}

fn note(input: RowInput<'_>, state: ModelState, in_use: bool) -> String {
    if input.waiting {
        return "Looking for the newest version…".into();
    }
    let size = megabytes(input.size);
    let installed = version(input.on_disk.installed());
    let offered = version(input.on_disk.offered());
    match state {
        ModelState::Running => {
            let received = megabytes(input.on_disk.received());
            format!("Downloading version {offered}: {received} of {size} MB")
        }
        ModelState::Missing => {
            let whose = if input.phrase.ours() {
                "our"
            } else {
                "LiveKit's"
            };
            format!("Not downloaded · {size} MB from {whose} releases on github.com")
        }
        ModelState::Update => {
            format!("Version {installed} · version {offered} is available, {size} MB")
        }
        ModelState::Failed | ModelState::Ready if in_use && input.loaded.version != installed => {
            format!("Version {installed} downloaded · used once recording restarts")
        }
        ModelState::Failed | ModelState::Ready => format!("Version {installed} downloaded"),
    }
}

fn problem(input: RowInput<'_>, state: ModelState) -> String {
    if input.chosen && !input.choice_error.is_empty() {
        return input.choice_error.to_owned();
    }
    let failure = input.failure;
    if failure.is_empty() {
        return String::new();
    }
    match (state, input.on_disk.installed()) {
        (ModelState::Failed, Some(version)) => {
            format!("The download failed: {failure}. Version {version} still works.")
        }
        (ModelState::Failed, None) => format!("The download failed: {failure}"),
        (ModelState::Missing | ModelState::Running | ModelState::Update | ModelState::Ready, _) => {
            failure.to_owned()
        }
    }
}

fn badge(input: RowInput<'_>, state: ModelState, in_use: bool) -> &'static str {
    if in_use {
        return "listening";
    }
    match state {
        ModelState::Update if !input.waiting => "update available",
        ModelState::Update
        | ModelState::Missing
        | ModelState::Running
        | ModelState::Failed
        | ModelState::Ready => "",
    }
}

fn actions(input: RowInput<'_>, state: ModelState, ready: bool) -> Vec<Choice> {
    let cancel = || vec![Choice::new("cancel", "cancel")];
    if input.waiting {
        return cancel();
    }
    let download = match state {
        ModelState::Running => return cancel(),
        ModelState::Missing => Some("download"),
        ModelState::Failed => Some("try again"),
        ModelState::Update => Some("update"),
        ModelState::Ready => None,
    };
    let download = download.map(|text| Choice::new(text, "download"));
    let remove = ready.then(|| Choice::new("remove", "remove"));
    download.into_iter().chain(remove).collect()
}

/// What a screen reader is told when the model gets into `state`; empty:
/// nothing. `asked`: its download was started here, so its end is news.
#[must_use]
pub fn news(phrase: Phrase, state: ModelState, failure: &str, asked: bool) -> String {
    let words = phrase.words();
    match state {
        ModelState::Running => format!("Downloading the model for {words}"),
        ModelState::Ready if asked => format!("The model for {words} is ready"),
        ModelState::Failed => format!("The download failed: {failure}"),
        ModelState::Ready | ModelState::Missing | ModelState::Update => String::new(),
    }
}

/// `7.4`
#[allow(clippy::cast_precision_loss)] // far below 2^53
fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1e6)
}

/// `0.0.1`; empty if there is none.
fn version(version: Option<Version>) -> String {
    version.map_or_else(String::new, |v| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Phrase::{HeyClipThat, HeyJarvis, VideoAufzeichnen};

    const NEW: &str = "Not listening: “hey clip that” is not downloaded. \
                       Download it below, or choose another phrase.";

    /// On, "hey clip that" chosen and downloaded, microphone recorded.
    fn on(listening: Option<Listening>) -> SwitchInput<'static> {
        SwitchInput {
            enabled: true,
            chosen: Some(HeyClipThat),
            microphone: true,
            listening,
            loaded: Loaded::default(),
            ready: &[HeyClipThat],
        }
    }

    fn says(input: SwitchInput<'_>) -> String {
        switch_view(input).status
    }

    #[test]
    fn the_loaded_model_is_id_and_version() {
        let model = HeyClipThat.built_in();
        let name = HeyClipThat.stored([model.file().as_str()])[0].name();
        let loaded = Loaded::parse(&name);
        assert_eq!((loaded.id, loaded.version), ("hey_clip_that", "0.0.1"));
        assert_eq!(Loaded::parse(""), Loaded::default());
        assert_eq!(Loaded::parse("what").id, "");
    }

    #[test]
    fn switched_off_it_says_what_it_would_do() {
        let off = SwitchInput {
            enabled: false,
            ..on(Some(Listening::Off))
        };
        assert_eq!(
            says(off),
            "Say “hey clip that” while recording to save the whole replay, like the hotkey does."
        );
        assert_eq!(
            says(SwitchInput {
                ready: &[HeyJarvis],
                ..off
            }),
            "Choose one of the downloaded phrases below first."
        );
        assert_eq!(
            says(SwitchInput { ready: &[], ..off }),
            "Say a phrase to save the whole replay. Download one below first."
        );
    }

    /// Each state with the model and without it. `None` is a daemon that is
    /// not running, or newer than this window.
    #[test]
    fn switched_on_every_state_has_its_text() {
        const SAY: &str = "Say “hey clip that” while recording to save the whole replay.";
        const LISTENS: &str = "Listening. Say “hey clip that” to save the whole replay.";
        const NO_MICROPHONE: &str = "Not listening: no microphone is being recorded.";
        const BLUETOOTH: &str = "Not listening: your Bluetooth microphone is left out. \
                                 Turn on “Bluetooth microphone” above to use it.";
        const FAILED: &str =
            "Not listening: detection failed. Pause and resume recording to try again.";
        for (state, with, without) in [
            (None, SAY, NEW),
            (Some(Listening::Off), SAY, NEW),
            (Some(Listening::Listening), LISTENS, LISTENS),
            (
                Some(Listening::NoModel),
                "Not listening yet. Pause and resume recording to start.",
                NEW,
            ),
            (Some(Listening::NoMicrophone), NO_MICROPHONE, NO_MICROPHONE),
            (Some(Listening::Bluetooth), BLUETOOTH, BLUETOOTH),
            (Some(Listening::Failed), FAILED, FAILED),
        ] {
            assert_eq!(says(on(state)), with, "{state:?}");
            let missing = SwitchInput {
                ready: &[HeyJarvis],
                ..on(state)
            };
            assert_eq!(says(missing), without, "{state:?} without the model");
        }
    }

    #[test]
    fn a_microphone_that_is_off_is_said_to_be() {
        let input = SwitchInput {
            microphone: false,
            ..on(Some(Listening::NoMicrophone))
        };
        assert_eq!(
            says(input),
            "Not listening: the microphone is off, see above."
        );
    }

    #[test]
    fn until_a_restart_it_listens_for_the_phrase_before() {
        let with = |loaded| {
            says(SwitchInput {
                loaded: Loaded::parse(loaded),
                ..on(Some(Listening::Listening))
            })
        };
        assert_eq!(
            with("hey_jarvis-2.2.0"),
            "Listening for “hey jarvis”. “hey clip that” is used once recording restarts."
        );
        let same = "Listening. Say “hey clip that” to save the whole replay.";
        assert_eq!(with("hey_clip_that-0.0.1"), same);
        // An older daemon that still runs after an update names none.
        assert_eq!(with(""), same);
    }

    #[test]
    fn the_switch_goes_on_only_with_the_model_and_off_always() {
        for (enabled, ready, usable, can_turn_on) in [
            (false, &[][..], false, false),
            (false, &[HeyJarvis], false, false),
            (false, &[HeyClipThat], true, true),
            (true, &[], true, false),
            (true, &[HeyClipThat], true, true),
        ] {
            let view = switch_view(SwitchInput {
                enabled,
                ready,
                ..on(None)
            });
            assert_eq!(
                (view.usable, view.can_turn_on),
                (usable, can_turn_on),
                "{enabled} {ready:?}"
            );
        }
    }

    #[test]
    fn the_look_for_updates_says_what_it_found() {
        let idle = UpdatesInput {
            checking: false,
            asked: false,
            failure: "",
            ready: &[],
            updatable: &[],
        };
        let says = |input| {
            let view = updates_view(input);
            assert_eq!(view.error, "", "{input:?}");
            view.note
        };
        assert_eq!(
            says(idle),
            "Models get better over time. When you use one of ours, this page asks github.com \
             for newer ones. Everything runs on this computer; what your microphone hears never \
             leaves it."
        );
        let asked = UpdatesInput {
            asked: true,
            ..idle
        };
        assert_eq!(says(asked), "Checked: downloads get the newest version.");
        let theirs = UpdatesInput {
            ready: &[HeyJarvis],
            ..asked
        };
        assert_eq!(says(theirs), "Checked: downloads get the newest version.");
        let ours = UpdatesInput {
            ready: &[HeyJarvis, VideoAufzeichnen],
            ..asked
        };
        assert_eq!(says(ours), "Checked: your models are up to date.");
        let newer = UpdatesInput {
            updatable: &[VideoAufzeichnen],
            ..ours
        };
        assert_eq!(says(newer), "Checked: a newer model is available above.");
        for input in [idle, newer] {
            let checking = UpdatesInput {
                checking: true,
                failure: "from the look before",
                ..input
            };
            assert_eq!(says(checking), "Asking github.com for newer models…");
        }
        let failed = UpdatesInput {
            failure: "no network",
            ..idle
        };
        assert_eq!(
            updates_view(failed).error,
            "Could not look for newer models: no network"
        );
    }

    #[test]
    fn only_our_models_are_looked_for() {
        assert!(!ours_here(&[]));
        assert!(!ours_here(&[HeyJarvis]));
        assert!(ours_here(&[HeyJarvis, HeyClipThat]));
        assert!(look_first(HeyClipThat, false));
        assert!(!look_first(HeyClipThat, true));
        assert!(!look_first(HeyJarvis, false));
    }

    /// Version 0.0.2 can be downloaded; `installed` is there.
    fn on_disk(installed: Option<&str>) -> OnDisk {
        let mut on_disk = OnDisk::default();
        on_disk.offer(Version::parse("0.0.2").unwrap());
        on_disk.found(installed.and_then(Version::parse));
        on_disk
    }

    fn running(installed: Option<&str>) -> OnDisk {
        let mut on_disk = on_disk(installed);
        assert!(on_disk.start());
        assert!(on_disk.arrived(1_234_567, 7_406_180));
        on_disk
    }

    fn failed(installed: Option<&str>) -> OnDisk {
        let mut on_disk = running(installed);
        on_disk.finished(Err("no network".into()));
        on_disk
    }

    fn row(on_disk: &OnDisk) -> RowInput<'_> {
        RowInput {
            phrase: HeyClipThat,
            on_disk,
            size: 7_406_180,
            failure: on_disk.failure(),
            waiting: false,
            chosen: false,
            choice_error: "",
            loaded: Loaded::default(),
        }
    }

    /// Note, problem, badge and pills.
    fn shows(input: RowInput<'_>) -> (String, String, &'static str, Vec<String>) {
        let view = row_view(input);
        let pills = view.actions.into_iter().map(|a| a.text).collect();
        (view.note, view.problem, view.badge, pills)
    }

    #[test]
    fn every_state_of_a_model_has_its_row() {
        for (on_disk, state, note, problem, badge, pills) in [
            (
                on_disk(None),
                ModelState::Missing,
                "Not downloaded · 7.4 MB from our releases on github.com",
                "",
                "",
                &["download"][..],
            ),
            (
                running(None),
                ModelState::Running,
                "Downloading version 0.0.2: 1.2 of 7.4 MB",
                "",
                "",
                &["cancel"],
            ),
            (
                running(Some("0.0.1")),
                ModelState::Running,
                "Downloading version 0.0.2: 1.2 of 7.4 MB",
                "",
                "",
                &["cancel"],
            ),
            (
                failed(None),
                ModelState::Failed,
                // Never seen: the problem takes its place.
                "Version  downloaded",
                "The download failed: no network",
                "",
                &["try again"],
            ),
            (
                failed(Some("0.0.1")),
                ModelState::Failed,
                "Version 0.0.1 downloaded",
                "The download failed: no network. Version 0.0.1 still works.",
                "",
                &["try again", "remove"],
            ),
            (
                on_disk(Some("0.0.1")),
                ModelState::Update,
                "Version 0.0.1 · version 0.0.2 is available, 7.4 MB",
                "",
                "update available",
                &["update", "remove"],
            ),
            (
                on_disk(Some("0.0.2")),
                ModelState::Ready,
                "Version 0.0.2 downloaded",
                "",
                "",
                &["remove"],
            ),
        ] {
            assert_eq!(on_disk.state(), state);
            let pills = pills.iter().map(|&p| p.to_owned()).collect();
            let want = (note.to_owned(), problem.to_owned(), badge, pills);
            assert_eq!(shows(row(&on_disk)), want, "{state:?}");
        }
    }

    #[test]
    fn a_pill_reports_what_to_do() {
        let values = |on_disk: &OnDisk| -> Vec<String> {
            let actions = row_view(row(on_disk)).actions;
            actions.into_iter().map(|a| a.value).collect()
        };
        assert_eq!(values(&on_disk(None)), ["download"]);
        assert_eq!(values(&running(None)), ["cancel"]);
        assert_eq!(values(&failed(None)), ["download"]);
        assert_eq!(values(&on_disk(Some("0.0.1"))), ["download", "remove"]);
    }

    #[test]
    fn hey_jarvis_comes_from_livekit() {
        let on_disk = on_disk(None);
        let view = row_view(RowInput {
            phrase: HeyJarvis,
            ..row(&on_disk)
        });
        assert_eq!(
            view.note,
            "Not downloaded · 7.4 MB from LiveKit's releases on github.com"
        );
    }

    #[test]
    fn waiting_for_the_newest_version_can_be_cancelled() {
        for on_disk in [on_disk(None), on_disk(Some("0.0.1")), failed(None)] {
            let (note, _, badge, pills) = shows(RowInput {
                waiting: true,
                ..row(&on_disk)
            });
            assert_eq!(note, "Looking for the newest version…");
            assert_eq!(badge, "");
            assert_eq!(pills, ["cancel"]);
        }
    }

    #[test]
    fn the_phrase_the_daemon_listens_for_is_marked() {
        let view = |on_disk: &OnDisk, loaded| {
            row_view(RowInput {
                loaded: Loaded::parse(loaded),
                ..row(on_disk)
            })
        };
        let (ready, update) = (on_disk(Some("0.0.2")), on_disk(Some("0.0.1")));
        let same = view(&ready, "hey_clip_that-0.0.2");
        assert!(same.in_use);
        assert_eq!(same.badge, "listening");
        assert_eq!(same.note, "Version 0.0.2 downloaded");
        // The daemon goes on with the model it has loaded.
        let older = view(&ready, "hey_clip_that-0.0.1");
        assert_eq!(older.badge, "listening");
        assert_eq!(
            older.note,
            "Version 0.0.2 downloaded · used once recording restarts"
        );
        assert_eq!(view(&update, "hey_clip_that-0.0.1").badge, "listening");
        for other in ["", "hey_jarvis-2.2.0"] {
            let view = view(&ready, other);
            assert!(!view.in_use, "{other}");
            assert_eq!(view.badge, "");
            assert_eq!(view.note, "Version 0.0.2 downloaded");
        }
    }

    #[test]
    fn a_phrase_without_its_model_cannot_be_chosen() {
        for (on_disk, chosen, usable) in [
            (on_disk(None), false, false),
            (running(None), false, false),
            (on_disk(Some("0.0.2")), false, true),
            (running(Some("0.0.1")), false, true),
            (failed(Some("0.0.1")), false, true),
            (on_disk(None), true, true),
        ] {
            let view = row_view(RowInput {
                chosen,
                ..row(&on_disk)
            });
            assert_eq!(view.usable, usable, "{on_disk:?} {chosen}");
        }
    }

    #[test]
    fn a_refused_choice_is_the_first_problem_of_the_chosen_phrase() {
        let on_disk = failed(Some("0.0.1"));
        let problem = |chosen| {
            let view = row_view(RowInput {
                chosen,
                choice_error: "cannot write the file",
                ..row(&on_disk)
            });
            view.problem
        };
        assert_eq!(problem(true), "cannot write the file");
        assert_eq!(
            problem(false),
            "The download failed: no network. Version 0.0.1 still works."
        );
    }

    #[test]
    fn a_model_that_cannot_be_removed_says_why() {
        let on_disk = on_disk(Some("0.0.2"));
        let view = row_view(RowInput {
            failure: "cannot delete it",
            ..row(&on_disk)
        });
        assert_eq!(view.problem, "cannot delete it");
    }

    #[test]
    fn a_screen_reader_hears_how_a_download_goes() {
        let says = |state, asked| news(HeyClipThat, state, "no network", asked);
        for asked in [false, true] {
            assert_eq!(says(ModelState::Missing, asked), "");
            assert_eq!(says(ModelState::Update, asked), "");
            assert_eq!(
                says(ModelState::Running, asked),
                "Downloading the model for hey clip that"
            );
            assert_eq!(
                says(ModelState::Failed, asked),
                "The download failed: no network"
            );
        }
        assert_eq!(
            says(ModelState::Ready, true),
            "The model for hey clip that is ready"
        );
        assert_eq!(says(ModelState::Ready, false), "", "it was there before");
    }
}
