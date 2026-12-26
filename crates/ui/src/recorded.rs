//! Which screen is recorded, in words (ADR 0029). No Qt here: the bridges
//! hand in the desktop's screens ([`crate::screens_bridge`]).

use furikaerukoto_core::source::{Screen, Source};

/// Said when the screen can't be told for certain.
const UNKNOWN: &str = "your screen";

/// The recorded screen. It is looked up once per source, so rearranging the
/// screens during a recording doesn't change its name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Recorded {
    source: Option<Source>,
    screen: Option<Screen>,
}

impl Recorded {
    /// The daemon reported `source`; `screens` lists the desktop's screens
    /// and is only asked if the source is a new one.
    pub fn follow(&mut self, source: Option<&Source>, screens: impl FnOnce() -> Vec<Screen>) {
        if self.source.as_ref() == source {
            return;
        }
        self.source = source.cloned();
        self.screen = source.and_then(|s| s.find(&screens()).cloned());
    }

    /// `DP-1`, or `your screen`.
    #[must_use]
    pub fn name(&self) -> &str {
        self.screen.as_ref().map_or(UNKNOWN, |s| &s.name)
    }

    /// `DP-1 (24E4)`: with the model, if there is one.
    #[must_use]
    pub fn name_and_model(&self) -> String {
        match &self.screen {
            Some(s) if !s.model.trim().is_empty() => format!("{} ({})", s.name, s.model.trim()),
            _ => self.name().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str, x: i32, model: &str) -> Screen {
        Screen {
            name: name.into(),
            model: model.into(),
            position: (x, 0),
            size: (1920, 1080),
        }
    }

    fn source(x: i32) -> Source {
        Source {
            position: Some((x, 0)),
            size: Some((1920, 1080)),
            mapping_id: None,
        }
    }

    #[test]
    fn names_the_screen_with_its_model() {
        let mut r = Recorded::default();
        assert_eq!(r.name(), "your screen");
        let screens = || vec![screen("DP-1", 0, "24E4"), screen("DP-2", 1920, " ")];
        r.follow(Some(&source(0)), screens);
        assert_eq!(
            (r.name(), r.name_and_model().as_str()),
            ("DP-1", "DP-1 (24E4)")
        );
        r.follow(Some(&source(1920)), screens);
        assert_eq!((r.name(), r.name_and_model().as_str()), ("DP-2", "DP-2"));
    }

    #[test]
    fn an_unknown_screen_is_not_guessed() {
        let mut r = Recorded::default();
        r.follow(Some(&source(7)), || vec![screen("DP-1", 0, "24E4")]);
        assert_eq!(r.name(), "your screen");
        assert_eq!(r.name_and_model(), "your screen");
    }

    #[test]
    fn rearranged_screens_keep_the_name_until_the_source_changes() {
        let mut r = Recorded::default();
        r.follow(Some(&source(0)), || vec![screen("DP-1", 0, "")]);
        r.follow(Some(&source(0)), || panic!("not asked again"));
        assert_eq!(r.name(), "DP-1");
        r.follow(None, || panic!("nothing to look up"));
        assert_eq!(r.name(), "your screen");
        r.follow(Some(&source(0)), || vec![screen("DP-2", 0, "")]);
        assert_eq!(r.name(), "DP-2");
    }
}
