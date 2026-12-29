//! Prints a comparison for people to read.

use crate::attributes::{attributes, tags};
use crate::diff::{Changed, Diff};
use crate::lines::{self, Line};
use crate::place::Place;
use crate::value::Value;
use std::collections::BTreeSet;
use std::io::{self, Write};

/// Unchanged lines to show around each change in a script.
const CONTEXT: usize = 2;
const LONGEST_VALUE: usize = 100;

pub struct Options {
    pub color: bool,
    /// Leave out property values and script lines.
    pub summary: bool,
}

pub struct Report<'a, W: Write> {
    pub old: &'a Place,
    pub new: &'a Place,
    pub diff: &'a Diff,
    pub options: Options,
    pub out: W,
}

const RED: &str = "31";
const GREEN: &str = "32";
const YELLOW: &str = "33";
const GRAY: &str = "90";

impl<W: Write> Report<'_, W> {
    fn line(&mut self, color: &str, text: &str) -> io::Result<()> {
        // Names and scripts come from the file, so do not let them control the terminal.
        let safe: String = text
            .chars()
            .map(|c| {
                if c.is_control() && c != '\t' {
                    '\u{fffd}'
                } else {
                    c
                }
            })
            .collect();
        if self.options.color && !color.is_empty() {
            writeln!(self.out, "\x1b[{color}m{safe}\x1b[0m")
        } else {
            writeln!(self.out, "{safe}")
        }
    }

    pub fn print(&mut self) -> io::Result<()> {
        for (place, label) in [(self.old, "old"), (self.new, "new")] {
            for warning in &place.warnings {
                self.line(YELLOW, &format!("warning: {label} file: {warning}"))?;
            }
        }
        let diff = self.diff;
        for (place, list, sign, color) in [
            (self.old, &diff.removed, '-', RED),
            (self.new, &diff.added, '+', GREEN),
        ] {
            for &i in list {
                let inside = place.walk(&[i]).len() - 1;
                let more = if inside > 0 {
                    format!(", {inside} inside")
                } else {
                    String::new()
                };
                let class = &place.class(i).name;
                self.line(color, &format!("{sign} {} ({class}{more})", place.path(i)))?;
            }
        }
        for change in &diff.changed {
            self.changed(change)?;
        }

        if !self.options.summary {
            for (list, label) in [(&diff.only_in_old, "old"), (&diff.only_in_new, "new")] {
                if !list.is_empty() {
                    let text = format!(
                        "note: only the {label} file saves these, so they were not compared: {}",
                        list.join(", ")
                    );
                    self.line(GRAY, &text)?;
                }
            }
        }
        if diff.is_empty() {
            return self.line("", "No differences found.");
        }
        let total = |place: &Place, list: &[usize]| place.walk(list).len();
        let (added, removed) = (total(self.new, &diff.added), total(self.old, &diff.removed));
        self.line(
            "",
            &format!(
                "{added} added, {removed} removed, {} changed",
                diff.changed.len()
            ),
        )
    }

    fn changed(&mut self, change: &Changed) -> io::Result<()> {
        let class = &self.new.class(change.new).name;
        self.line(
            YELLOW,
            &format!("~ {} ({class})", self.new.path(change.new)),
        )?;
        if change.moved {
            self.line("", &format!("    moved from {}", self.old.path(change.old)))?;
        }
        if self.options.summary {
            if !change.properties.is_empty() {
                self.line("", &format!("    {}", change.properties.join(", ")))?;
            }
            return Ok(());
        }
        for name in &change.properties {
            let (Some(old), Some(new)) = (
                self.old.property(change.old, name),
                self.new.property(change.new, name),
            ) else {
                continue;
            };
            match (name.as_str(), old, new) {
                ("Source", Value::Bytes(a), Value::Bytes(b)) => self.script(a, b)?,
                ("AttributesSerialize", Value::Bytes(a), Value::Bytes(b)) => {
                    match (attributes(a), attributes(b)) {
                        (Some(a), Some(b)) => {
                            let names: BTreeSet<_> = a.keys().chain(b.keys()).collect();
                            for name in names {
                                let show = |v: Option<&String>| {
                                    v.map_or("(not set)".into(), |v| shorten(v))
                                };
                                let (x, y) = (a.get(name), b.get(name));
                                if x != y {
                                    let text =
                                        format!("    attribute {name}: {} -> {}", show(x), show(y));
                                    self.line("", &text)?;
                                }
                            }
                        }
                        _ => self.line("", "    attributes changed")?,
                    }
                }
                ("Tags", Value::Bytes(a), Value::Bytes(b)) => {
                    let (a, b) = (tags(a), tags(b));
                    let show = |t: &[String]| {
                        if t.is_empty() {
                            "none".into()
                        } else {
                            t.join(", ")
                        }
                    };
                    self.line("", &format!("    Tags: {} -> {}", show(&a), show(&b)))?;
                }
                _ => {
                    let (a, b) = (show(old, self.old), show(new, self.new));
                    self.line("", &format!("    {name}: {a} -> {b}"))?;
                }
            }
        }
        Ok(())
    }

    fn script(&mut self, old: &[u8], new: &[u8]) -> io::Result<()> {
        let (old, new) = (String::from_utf8_lossy(old), String::from_utf8_lossy(new));
        let lines = lines::compare(&old, &new);
        let changes: Vec<usize> = (0..lines.len())
            .filter(|i| !matches!(lines[*i], Line::Same(_)))
            .collect();
        if changes.is_empty() {
            return self.line("", "    Source: only the line endings changed");
        }

        let mut near = vec![false; lines.len()];
        for i in changes {
            let end = (i + CONTEXT + 1).min(lines.len());
            near[i.saturating_sub(CONTEXT)..end].fill(true);
        }
        let (mut old_number, mut new_number) = (0, 0);
        let mut skipped = true;
        for (line, near) in lines.iter().zip(near) {
            old_number += !matches!(line, Line::Added(_)) as usize;
            new_number += !matches!(line, Line::Removed(_)) as usize;
            if !near {
                skipped = true;
                continue;
            }
            if std::mem::take(&mut skipped) {
                let number = if matches!(line, Line::Removed(_)) {
                    old_number
                } else {
                    new_number
                };
                self.line(GRAY, &format!("    Source, line {number}:"))?;
            }
            match line {
                Line::Same(text) => self.line("", &format!("        {text}"))?,
                Line::Removed(text) => self.line(RED, &format!("      - {text}"))?,
                Line::Added(text) => self.line(GREEN, &format!("      + {text}"))?,
            }
        }
        Ok(())
    }
}

fn shorten(text: &str) -> String {
    if text.chars().count() <= LONGEST_VALUE {
        return text.into();
    }
    text.chars()
        .take(LONGEST_VALUE)
        .chain("...".chars())
        .collect()
}

/// Enough digits to be exact, without tails like 0.10000000149.
fn numbers(list: &[f32]) -> String {
    list.iter()
        .map(f32::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn show(value: &Value, place: &Place) -> String {
    match value {
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Double(n) => n.to_string(),
        Value::Floats(n) => numbers(n),
        Value::Rgb([r, g, b]) => format!("rgb({r}, {g}, {b})"),
        Value::CFrame(n) if n[3..] == [1., 0., 0., 0., 1., 0., 0., 0., 1.] => numbers(&n[..3]),
        Value::CFrame(n) => format!("{} (rotation {})", numbers(&n[..3]), numbers(&n[3..])),
        Value::Ref(Some(i)) => place.path(*i),
        Value::Ref(None) | Value::Nothing => "(nothing)".into(),
        Value::Text(text) => shorten(text),
        Value::Bytes(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) if !text.contains('\0') => shorten(&format!("{text:?}")),
            _ => format!("(binary data, {} bytes)", bytes.len()),
        },
    }
}
