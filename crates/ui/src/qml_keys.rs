//! Compares the keys that `qml/` reads from the maps made here with the keys
//! those maps have (#149). QML turns a wrong one into `undefined`, which gives
//! a warning only where the value is assigned to a typed property.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use cxx_qt_lib::{QList, QMap, QMapPair_QString_QVariant, QString, QVariant};

use crate::config_bridge::choices;
use crate::demo::sample_clips;
use crate::library::{Date, library_view};
use crate::library_bridge::groups_variant;
use crate::now::{NowView, ticks};
use crate::now_bridge::view_variant;
use crate::settings_view::Choice;

type Map = QMap<QMapPair_QString_QVariant>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Now,
    Tick,
    Day,
    Clip,
    Choice,
}

/// The expressions in `qml/` that are one of the maps. One that ends with `[`
/// is a list of them. Nothing finds a new one: it has to be added here.
const READERS: [(&str, &str, Kind); 17] = [
    ("NowPage.qml", "view", Kind::Now),
    ("NowPage.qml", "page.view", Kind::Now),
    ("NowPage.qml", "modelData", Kind::Tick),
    ("LibraryPage.qml", "g", Kind::Day),
    ("LibraryPage.qml", "group.modelData", Kind::Day),
    ("LibraryPage.qml", "c", Kind::Clip),
    ("LibraryPage.qml", "flat[", Kind::Clip),
    ("LibraryPage.qml", "modelData", Kind::Clip),
    ("ClipCard.qml", "entry", Kind::Clip),
    ("ClipCard.qml", "card.entry", Kind::Clip),
    ("DetailsPanel.qml", "entry", Kind::Clip),
    ("DetailsPanel.qml", "panel.entry", Kind::Clip),
    ("ConfirmDelete.qml", "clip", Kind::Clip),
    ("ClipPlayer.qml", "entry", Kind::Clip),
    ("ClipPlayer.qml", "root.entry", Kind::Clip),
    ("Main.qml", "root.playing", Kind::Clip),
    ("ChoicePills.qml", "modelData", Kind::Choice),
];

fn part_of_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The names read from `reader` in `qml`: `caption` in `view.caption`.
fn keys_read(qml: &str, reader: &str) -> BTreeSet<String> {
    qml.match_indices(reader)
        .filter(|(at, _)| !qml[..*at].ends_with(|c| part_of_name(c) || c == '.'))
        .filter_map(|(at, _)| {
            let mut rest = &qml[at + reader.len()..];
            if reader.ends_with('[') {
                rest = rest.split_once(']')?.1;
            }
            let rest = rest.strip_prefix('?').unwrap_or(rest).strip_prefix('.')?;
            let key = rest.split(|c| !part_of_name(c)).next()?;
            (!key.is_empty()).then(|| key.to_owned())
        })
        .collect()
}

fn map(value: &QVariant) -> Map {
    value.value().expect("a map")
}

fn first(list: &QVariant) -> Map {
    let list: QList<QVariant> = list.value().expect("a list");
    map(list.get(0).expect("not empty"))
}

fn at(map: &Map, key: &str) -> QVariant {
    map.get(&QString::from(key)).expect(key)
}

/// The keys of each map, from the code that makes it.
fn keys_made() -> BTreeMap<Kind, BTreeSet<String>> {
    let now = map(&view_variant(&NowView {
        ticks: ticks(60),
        ..NowView::default()
    }));
    let today = Date {
        year: 2026,
        month: 12,
        day: 26,
    };
    let days = library_view(&sample_clips(today, "/c"), today);
    let day = first(&groups_variant(&days, &HashMap::new()));
    let choice = first(&choices(&[Choice {
        value: String::new(),
        text: String::new(),
    }]));
    let (tick, clip) = (first(&at(&now, "ticks")), first(&at(&day, "clips")));
    [
        (Kind::Now, now),
        (Kind::Tick, tick),
        (Kind::Day, day),
        (Kind::Clip, clip),
        (Kind::Choice, choice),
    ]
    .into_iter()
    .map(|(kind, map)| (kind, map.iter().map(|(key, _)| key.to_string()).collect()))
    .collect()
}

#[test]
fn finds_the_keys_read() {
    let read = |qml, reader| Vec::from_iter(keys_read(qml, reader));
    assert_eq!(read("a: view.b + view?.c.d", "view"), ["b", "c"]);
    assert_eq!(
        read("page.view.b; review.c; views.d; view", "view"),
        [""; 0]
    );
    assert_eq!(read("l[i + 1].b; l.length", "l["), ["b"]);
}

#[test]
fn qml_reads_the_keys_the_maps_have() {
    let made = keys_made();
    let mut unread = made.clone();
    let mut wrong = Vec::new();
    for (file, reader, kind) in READERS {
        let path = format!("{}/qml/{file}", env!("CARGO_MANIFEST_DIR"));
        let read = keys_read(&std::fs::read_to_string(&path).expect(&path), reader);
        if read.is_empty() {
            wrong.push(format!(
                "{file} reads nothing from {reader}; renamed? Then update READERS"
            ));
        }
        for key in read {
            if !made[&kind].contains(&key) {
                wrong.push(format!("{file}: {reader}.{key}: {kind:?} has no such key"));
            }
            unread.get_mut(&kind).expect("made").remove(&key);
        }
    }
    for (kind, keys) in unread {
        for key in keys {
            wrong.push(format!("no QML reads {key} of {kind:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
