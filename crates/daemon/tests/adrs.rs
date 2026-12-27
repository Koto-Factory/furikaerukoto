//! The ADRs in `docs/adr` have unique numbers, and each `Amends:` has its
//! "amended by" in the other ADR's status, and the other way round.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// What the head of one ADR says about others.
struct Adr {
    file: String,
    amends: BTreeSet<String>,
    amended_by: BTreeSet<String>,
}

/// Whether the file `name` in `docs/adr` is an ADR: not the template, a README
/// or an editor's swap file.
fn is_adr(name: &str) -> bool {
    let markdown = Path::new(name).extension().is_some_and(|e| e == "md");
    markdown && name.starts_with(|c: char| c.is_ascii_digit()) && name != "0000-template.md"
}

/// The field `- **name:** …` in the head of an ADR, with its continuation
/// lines and without what is in parentheses. Empty if there is none.
fn field(text: &str, name: &str) -> String {
    let head = text.split("\n## ").next().unwrap_or_default();
    let start = format!("**{name}:**");
    let value = head
        .split("\n- ")
        .find_map(|f| f.strip_prefix(&start))
        .unwrap_or_default();
    let mut depth = 0;
    let mut outside = String::new();
    for c in value.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ if depth == 0 => outside.push(c),
            _ => {}
        }
    }
    outside
}

/// The ADR numbers in `text`.
fn numbers(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_owned)
        .collect()
}

/// Everything wrong with `files` (name and text), one line each.
fn problems(files: &[(String, String)]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut adrs: BTreeMap<&str, Adr> = BTreeMap::new();
    for (file, text) in files {
        let number = file.split('-').next().unwrap_or_default();
        if !text.starts_with(&format!("# {number}. ")) {
            problems.push(format!("{file}: the title does not start with {number}"));
        }
        let status = field(text, "Status").to_lowercase();
        let known = ["proposed", "accepted", "amended by", "superseded by"];
        if !known.iter().any(|s| status.trim_start().starts_with(s)) {
            problems.push(format!("{file}: no readable status"));
        }
        let marks = status.split_once("amended by").map_or("", |(_, m)| m);
        let marks = marks.split("superseded").next().unwrap_or_default();
        let adr = Adr {
            file: file.clone(),
            amends: numbers(&field(text, "Amends")),
            amended_by: numbers(marks),
        };
        if let Some(other) = adrs.insert(number, adr) {
            problems.push(format!("{file}: {} has the same number", other.file));
        }
    }
    for (number, adr) in &adrs {
        for other in &adr.amends {
            match adrs.get(other.as_str()) {
                None => problems.push(format!("{}: amends {other}, which is missing", adr.file)),
                Some(o) if !o.amended_by.contains(*number) => problems.push(format!(
                    "{}: \"amended by {number}\" is missing in the status",
                    o.file
                )),
                Some(_) => {}
            }
        }
        for other in &adr.amended_by {
            match adrs.get(other.as_str()) {
                None => problems.push(format!(
                    "{}: amended by {other}, which is missing",
                    adr.file
                )),
                Some(o) if !o.amends.contains(*number) => {
                    problems.push(format!("{}: \"Amends: {number}\" is missing", o.file));
                }
                Some(_) => {}
            }
        }
    }
    problems
}

#[test]
fn numbers_are_unique_and_amendments_are_marked_on_both_sides() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/adr");
    let mut files: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap())
        .map(|e| (e.file_name().into_string().unwrap(), e.path()))
        .filter(|(name, _)| is_adr(name))
        .map(|(name, path)| (name, std::fs::read_to_string(path).unwrap()))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no ADRs in {}", dir.display());
    let problems = problems(&files);
    assert!(problems.is_empty(), "docs/adr:\n{}", problems.join("\n"));
}

/// The spellings in use: a line break, other numbers in parentheses, a
/// semicolon.
#[test]
fn problems_name_the_file_and_the_missing_mark() {
    let adr = |file: &str, head: &str| {
        let number = &file[..4];
        let text = format!("# {number}. Title\n\n{head}\n\n## Context\n\nAmends 0009.\n");
        (file.to_owned(), text)
    };
    let first = |status: &str| adr("0001-a.md", &format!("- **Status:** {status}"));
    let second = adr(
        "0002-b.md",
        "- **Status:** Accepted\n- **Amends:** the brief (see 0007, section\n  2),\n  0001 (all)",
    );

    let marked = first("Proposed; amended by 0002 (proposed)");
    assert_eq!(problems(&[marked.clone(), second.clone()]), [""; 0]);
    assert_eq!(
        problems(&[first("Accepted"), second.clone()]),
        ["0001-a.md: \"amended by 0002\" is missing in the status"]
    );
    assert_eq!(
        problems(&[marked.clone(), adr("0002-b.md", "- **Status:** Accepted")]),
        ["0002-b.md: \"Amends: 0001\" is missing"]
    );
    assert_eq!(
        problems(&[
            marked,
            second,
            adr("0002-c.md", "- **Status:** Accepted\n- **Amends:** 0001")
        ]),
        ["0002-c.md: 0002-b.md has the same number"]
    );
    for head in [
        "- **Date:** 2026-12-26",
        "- **Status:**",
        "- Status: Accepted",
    ] {
        assert_eq!(
            problems(&[adr("0001-a.md", head)]),
            ["0001-a.md: no readable status"],
            "{head}"
        );
    }
}

#[test]
fn only_adrs_are_read() {
    assert!(is_adr("0033-custom-title-bar.md"));
    for other in [
        "0000-template.md",
        "README.md",
        ".0033-custom-title-bar.md.swp",
        "0033-custom-title-bar.md~",
    ] {
        assert!(!is_adr(other), "{other}");
    }
}
