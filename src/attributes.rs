//! Attributes and tags are saved as one block of bytes. This splits them up.

use crate::value::Reader;
use std::collections::BTreeMap;

/// Name and value of each attribute, or None if there is one this version cannot read.
pub fn attributes(data: &[u8]) -> Option<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    if data.is_empty() {
        return Some(out);
    }
    let mut r = Reader::new(data);
    let floats = |r: &mut Reader, count: usize| {
        let numbers: Option<Vec<_>> = (0..count)
            .map(|_| Some(r.f32().ok()?.to_string()))
            .collect();
        Some(numbers?.join(", "))
    };
    for _ in 0..r.u32().ok()? {
        let name = r.text().ok()?;
        let value = match r.u8().ok()? {
            0x02 => format!("{:?}", r.text().ok()?),
            0x03 => (r.u8().ok()? != 0).to_string(),
            0x04 => r.i32().ok()?.to_string(),
            0x05 => floats(&mut r, 1)?,
            0x06 => r.f64().ok()?.to_string(),
            0x0e => format!("BrickColor {}", r.u32().ok()?),
            0x0f | 0x11 => floats(&mut r, 3)?,
            0x10 | 0x1b => floats(&mut r, 2)?,
            _ => return None,
        };
        out.insert(name, value);
    }
    (r.remaining() == 0).then_some(out)
}

pub fn tags(data: &[u8]) -> Vec<String> {
    let mut tags: Vec<_> = data
        .split(|b| *b == 0)
        .filter(|t| !t.is_empty())
        .map(|t| String::from_utf8_lossy(t).into_owned())
        .collect();
    tags.sort();
    tags
}
