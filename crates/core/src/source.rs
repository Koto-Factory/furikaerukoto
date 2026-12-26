//! What is recorded, as the portal describes it, and which of the desktop's
//! screens that is (ADR 0029). The daemon only knows the first half; the app
//! knows the screens.

/// The recorded screen, in the portal's words. Every part can be missing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Source {
    /// Top left corner in the desktop's layout.
    pub position: Option<(i32, i32)>,
    /// Width and height in the desktop's layout.
    pub size: Option<(i32, i32)>,
    /// The portal's `mapping_id`: the output's name on KDE, but the
    /// specification only promises an identifier.
    pub mapping_id: Option<String>,
}

/// One of the desktop's screens.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Screen {
    /// The output's name, such as `DP-1`.
    pub name: String,
    /// The model; may be empty, and two screens can share it.
    pub model: String,
    /// Top left corner in the desktop's layout.
    pub position: (i32, i32),
    /// Width and height in the desktop's layout.
    pub size: (i32, i32),
}

impl Source {
    /// The screen this is: the only one with its position and size, or else
    /// the only one whose name is its `mapping_id`. `None` rather than a
    /// guess.
    #[must_use]
    pub fn find<'a>(&self, screens: &'a [Screen]) -> Option<&'a Screen> {
        let geometry = self.position.zip(self.size);
        only(screens, |s| Some((s.position, s.size)) == geometry).or_else(|| {
            let id = self.mapping_id.as_deref().filter(|id| !id.is_empty())?;
            only(screens, |s| s.name == id)
        })
    }
}

/// The screen that `matches`, if exactly one does.
fn only(screens: &[Screen], matches: impl Fn(&Screen) -> bool) -> Option<&Screen> {
    let mut found = screens.iter().filter(|s| matches(s));
    found.next().filter(|_| found.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str, x: i32) -> Screen {
        Screen {
            name: name.into(),
            model: "24E4".into(),
            position: (x, 0),
            size: (1920, 1080),
        }
    }

    fn source(x: i32, mapping_id: Option<&str>) -> Source {
        Source {
            position: Some((x, 0)),
            size: Some((1920, 1080)),
            mapping_id: mapping_id.map(str::to_owned),
        }
    }

    fn name<'a>(source: &Source, screens: &'a [Screen]) -> Option<&'a str> {
        source.find(screens).map(|s| s.name.as_str())
    }

    #[test]
    fn position_tells_equal_screens_apart() {
        let screens = [screen("DP-1", 0), screen("DP-2", 1920)];
        assert_eq!(name(&source(0, None), &screens), Some("DP-1"));
        assert_eq!(name(&source(1920, None), &screens), Some("DP-2"));
    }

    #[test]
    fn the_mapping_id_helps_where_the_geometry_does_not() {
        let screens = [screen("DP-1", 0), screen("DP-2", 1920)];
        // No position at all.
        let only_id = Source {
            mapping_id: Some("DP-2".into()),
            ..Source::default()
        };
        assert_eq!(name(&only_id, &screens), Some("DP-2"));
        // A geometry no screen has, as with other units.
        assert_eq!(name(&source(2880, Some("DP-2")), &screens), Some("DP-2"));
        // Mirrored screens.
        let mirrored = [screen("DP-1", 0), screen("DP-2", 0)];
        assert_eq!(name(&source(0, Some("DP-2")), &mirrored), Some("DP-2"));
    }

    #[test]
    fn it_never_guesses() {
        let screens = [screen("DP-1", 0), screen("DP-2", 1920)];
        assert_eq!(name(&Source::default(), &screens), None);
        assert_eq!(name(&source(0, None), &[]), None);
        assert_eq!(name(&source(5000, Some("region-7")), &screens), None);
        let mirrored = [screen("DP-1", 0), screen("DP-2", 0)];
        assert_eq!(name(&source(0, None), &mirrored), None);
        // Even with a single screen, a geometry that doesn't fit is no match.
        assert_eq!(name(&source(5000, None), &screens[..1]), None);
    }

    #[test]
    fn a_position_without_a_size_is_not_enough() {
        let half = Source {
            size: None,
            ..source(0, None)
        };
        assert_eq!(name(&half, &[screen("DP-1", 0)]), None);
    }

    #[test]
    fn an_empty_mapping_id_matches_nothing() {
        let unnamed = [screen("", 1920)];
        assert_eq!(name(&source(0, Some("")), &unnamed), None);
    }
}
