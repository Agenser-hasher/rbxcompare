//! Builds small files in memory, so every test shows exactly what it compares.

use rbxcompare::diff::{self, Diff};
use rbxcompare::place::Place;
use rbxcompare::report::{Options, Report};

#[derive(Clone)]
struct Item {
    name: &'static str,
    parent: i32,
    source: String,
    id: u8,
    link: i32,
}

fn item(name: &'static str, parent: i32) -> Item {
    Item {
        name,
        parent,
        source: String::new(),
        id: 0,
        link: -1,
    }
}

fn interleave<const N: usize>(rows: Vec<[u8; N]>) -> Vec<u8> {
    (0..N)
        .flat_map(|b| rows.iter().map(move |r| r[b]).collect::<Vec<_>>())
        .collect()
}

fn referents(list: &[i32]) -> Vec<u8> {
    let mut last = 0;
    let step = |n: &i32| {
        let d = n - last;
        last = *n;
        (((d << 1) ^ (d >> 31)) as u32).to_be_bytes()
    };
    interleave(list.iter().map(step).collect())
}

fn string(text: &str) -> Vec<u8> {
    [&(text.len() as u32).to_le_bytes(), text.as_bytes()].concat()
}

fn chunk(name: &[u8; 4], data: Vec<u8>) -> Vec<u8> {
    let size = (data.len() as u32).to_le_bytes();
    [&name[..], &[0; 4], &size, &[0; 4], &data].concat()
}

fn property(name: &str, kind: u8, values: Vec<u8>) -> Vec<u8> {
    chunk(
        b"PROP",
        [&0u32.to_le_bytes()[..], &string(name), &[kind], &values].concat(),
    )
}

/// A file where every instance is a ModuleScript.
fn file(items: &[Item]) -> Vec<u8> {
    let count = (items.len() as u32).to_le_bytes();
    let ids: Vec<i32> = (0..items.len() as i32).collect();
    let parents: Vec<i32> = items.iter().map(|i| i.parent).collect();
    let links: Vec<i32> = items.iter().map(|i| i.link).collect();
    let unique = items.iter().map(|i| [i.id; 16]).collect();
    [
        b"<roblox!\x89\xff\r\n\x1a\n".to_vec(),
        vec![0; 18],
        chunk(
            b"INST",
            [
                &[0; 4][..],
                &string("ModuleScript"),
                &[0],
                &count,
                &referents(&ids),
            ]
            .concat(),
        ),
        property(
            "Name",
            1,
            items.iter().flat_map(|i| string(i.name)).collect(),
        ),
        property(
            "Source",
            1,
            items.iter().flat_map(|i| string(&i.source)).collect(),
        ),
        property("Link", 0x13, referents(&links)),
        property("UniqueId", 0x1f, interleave::<16>(unique)),
        chunk(
            b"PRNT",
            [&[0][..], &count, &referents(&ids), &referents(&parents)].concat(),
        ),
        chunk(b"END\0", b"</roblox>".to_vec()),
    ]
    .concat()
}

fn compare(old: &[Item], new: &[Item]) -> (Diff, String) {
    let (old, new) = (
        Place::parse(&file(old)).unwrap(),
        Place::parse(&file(new)).unwrap(),
    );
    assert!(old.warnings.is_empty(), "{:?}", old.warnings);
    let diff = diff::compare(&old, &new, false);
    let mut out = Vec::new();
    let options = Options {
        color: false,
        summary: false,
    };
    Report {
        old: &old,
        new: &new,
        diff: &diff,
        options,
        out: &mut out,
    }
    .print()
    .unwrap();
    (diff, String::from_utf8(out).unwrap())
}

#[test]
fn a_file_equals_itself() {
    let items = [item("A", -1), item("B", 0), item("B", 0)];
    let (diff, text) = compare(&items, &items);
    assert!(diff.is_empty());
    assert_eq!(text, "No differences found.\n");
}

#[test]
fn saving_in_another_order_is_not_a_change() {
    let mut old = [item("A", -1), item("B", 0), item("C", 0)];
    old[1].link = 2;
    let mut new = [item("C", 2), item("B", 2), item("A", -1)];
    new[1].link = 0;
    assert!(compare(&old, &new).0.is_empty());
}

#[test]
fn script_changes_show_the_lines() {
    let mut old = [item("Main", -1)];
    old[0].source = "one\ntwo\nthree\nfour\nfive".into();
    let mut new = old.clone();
    new[0].source = "one\ntwo\nthree\nFOUR\nfive".into();
    let expected = "\
~ Main (ModuleScript)
    Source, line 2:
        two
        three
      - four
      + FOUR
        five
0 added, 0 removed, 1 changed
";
    assert_eq!(compare(&old, &new).1, expected);
}

#[test]
fn added_groups_are_listed_once() {
    let old = [item("A", -1)];
    let new = [
        item("A", -1),
        item("Map", 0),
        item("Tree", 1),
        item("Leaf", 2),
    ];
    let expected = "+ A.Map (ModuleScript, 2 inside)\n3 added, 0 removed, 0 changed\n";
    assert_eq!(compare(&old, &new).1, expected);
    let expected = "- A.Map (ModuleScript, 2 inside)\n0 added, 3 removed, 0 changed\n";
    assert_eq!(compare(&new, &old).1, expected);
}

#[test]
fn removing_one_of_many_same_named_items_is_one_change() {
    let mut old = vec![item("A", -1)];
    for n in 0..50 {
        let mut part = item("Part", 0);
        part.source = n.to_string();
        old.push(part);
    }
    let mut new = old.clone();
    new.remove(10);
    let (diff, _) = compare(&old, &new);
    assert_eq!(
        (diff.removed.len(), diff.added.len(), diff.changed.len()),
        (1, 0, 0)
    );
    assert_eq!(diff.removed, [10]);
}

#[test]
fn unique_ids_follow_renamed_and_moved_items() {
    let mut old = [item("A", -1), item("B", -1), item("Tool", 0)];
    for (i, item) in old.iter_mut().enumerate() {
        item.id = i as u8 + 1;
    }
    let mut new = old.clone();
    new[2].parent = 1;
    new[2].name = "Sword";
    let expected = "\
~ B.Sword (ModuleScript)
    moved from A.Tool
    Name: \"Tool\" -> \"Sword\"
0 added, 0 removed, 1 changed
";
    assert_eq!(compare(&old, &new).1, expected);
}

#[test]
fn changed_links_are_found() {
    let mut old = [item("A", -1), item("B", -1), item("C", -1)];
    old[0].link = 1;
    let mut new = old.clone();
    new[0].link = 2;
    assert!(compare(&old, &new).1.contains("    Link: B -> C\n"));
}

#[test]
fn names_cannot_control_the_terminal() {
    let (_, text) = compare(&[item("A", -1)], &[item("A", -1), item("\x1b[2J", 0)]);
    assert!(!text.contains('\x1b'));
}

#[test]
fn wrong_files_get_a_clear_error() {
    let error = |data: &[u8]| Place::parse(data).err().unwrap();
    assert!(error(b"<roblox xmlns=...").contains("XML"));
    assert!(error(b"PNG").contains("not a Roblox"));
}

#[test]
fn damaged_files_never_crash() {
    let good = file(&[item("A", -1), item("B", 0), item("C", 1)]);
    for end in 0..good.len() {
        let _ = Place::parse(&good[..end]);
    }
    for at in 0..good.len() {
        for value in [0, 1, 0x7f, 0xff] {
            let mut bad = good.clone();
            bad[at] = value;
            if let Ok(place) = Place::parse(&bad) {
                let good = Place::parse(&good).unwrap();
                diff::compare(&good, &place, true);
            }
        }
    }
}

#[test]
fn a_loop_in_the_tree_is_an_error() {
    let data = file(&[item("A", 1), item("B", 0)]);
    assert!(Place::parse(&data).err().unwrap().contains("damaged"));
}
