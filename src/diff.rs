//! Works out which instances are the same in both files, then what changed in them.

use crate::place::Place;
use crate::value::Value;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

/// Ids that Studio manages itself. They change without anyone editing anything.
const NOISE: [&str; 3] = ["HistoryId", "ScriptGuid", "UniqueId"];

pub struct Changed {
    pub old: usize,
    pub new: usize,
    pub moved: bool,
    pub properties: Vec<String>,
}

#[derive(Default)]
pub struct Diff {
    /// Only the top of each removed or added group.
    pub removed: Vec<usize>,
    pub added: Vec<usize>,
    pub changed: Vec<Changed>,
    /// Properties that only one file has for a class, as "Class.Property".
    pub only_in_old: Vec<String>,
    pub only_in_new: Vec<String>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.added.is_empty() && self.changed.is_empty()
    }
}

/// Pairs of matching instances, looked up from either side.
struct Matches {
    to_new: Vec<Option<usize>>,
    to_old: Vec<Option<usize>>,
}

impl Matches {
    fn add(&mut self, old: usize, new: usize, queue: &mut Vec<(usize, usize)>) {
        self.to_new[old] = Some(new);
        self.to_old[new] = Some(old);
        queue.push((old, new));
    }
}

pub fn compare(old: &Place, new: &Place, include_noise: bool) -> Diff {
    let matches = match_instances(old, new);
    let mut diff = Diff::default();

    let is_noise = |name: &str| !include_noise && NOISE.contains(&name);
    let columns = |place: &Place| {
        let mut all: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for class in &place.classes {
            let names = class.properties.keys().filter(|n| !is_noise(n)).cloned();
            all.entry(class.name.clone()).or_default().extend(names);
        }
        all
    };
    let (old_columns, new_columns) = (columns(old), columns(new));
    for (class, old_names) in &old_columns {
        if let Some(new_names) = new_columns.get(class) {
            let list = |a: &BTreeSet<String>, b: &BTreeSet<String>| {
                a.difference(b)
                    .map(|n| format!("{class}.{n}"))
                    .collect::<Vec<_>>()
            };
            diff.only_in_old.extend(list(old_names, new_names));
            diff.only_in_new.extend(list(new_names, old_names));
        }
    }

    for i in old.walk(&old.roots) {
        let parent_gone = old.instances[i]
            .parent
            .is_some_and(|p| matches.to_new[p].is_none());
        match matches.to_new[i] {
            None if !parent_gone => diff.removed.push(i),
            None => {}
            Some(j) => {
                let expected = old.instances[i].parent.map(|p| matches.to_new[p]);
                let moved = expected != new.instances[j].parent.map(Some);
                let properties = changed_properties(old, new, i, j, &matches, &is_noise);
                if moved || !properties.is_empty() {
                    diff.changed.push(Changed {
                        old: i,
                        new: j,
                        moved,
                        properties,
                    });
                }
            }
        }
    }
    for j in new.walk(&new.roots) {
        let parent_is_new = new.instances[j]
            .parent
            .is_some_and(|p| matches.to_old[p].is_none());
        if matches.to_old[j].is_none() && !parent_is_new {
            diff.added.push(j);
        }
    }
    diff
}

fn changed_properties(
    old: &Place,
    new: &Place,
    i: usize,
    j: usize,
    matches: &Matches,
    is_noise: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let (old_row, new_row) = (old.instances[i].row, new.instances[j].row);
    let new_properties = &new.class(j).properties;
    let mut out = Vec::new();
    for (name, column) in &old.class(i).properties {
        let Some(new_column) = new_properties.get(name) else {
            continue;
        };
        let same = match (&column[old_row], &new_column[new_row]) {
            // A link is unchanged if it still points to the matching instance.
            (Value::Ref(Some(a)), Value::Ref(Some(b))) => matches.to_new[*a] == Some(*b),
            (a, b) => a == b,
        };
        if !same && !is_noise(name) {
            out.push(name.clone());
        }
    }
    out
}

fn match_instances(old: &Place, new: &Place) -> Matches {
    let mut matches = Matches {
        to_new: vec![None; old.instances.len()],
        to_old: vec![None; new.instances.len()],
    };
    let mut queue = Vec::new();

    // 1. Studio gives instances a UniqueId, which survives renaming and moving.
    let new_ids = unique_ids(new);
    let mut same_id: Vec<_> = unique_ids(old)
        .into_iter()
        .filter_map(|(id, i)| Some((i, *new_ids.get(id)?)))
        .filter(|(i, j)| old.class(*i).name == new.class(*j).name)
        .collect();
    same_id.sort_unstable();
    for (i, j) in same_id {
        matches.add(i, j, &mut queue);
    }

    // 2. Everything else is matched by where it is, its class and its name.
    let shared = shared_columns(old, new);
    let (old_prints, new_prints) = (
        Fingerprints::of(old, &shared),
        Fingerprints::of(new, &shared),
    );
    let mut pair_up = |old_list: &[usize], new_list: &[usize], queue: &mut Vec<_>| {
        // Prefer an exact copy with the same contents, then the same properties, then the order.
        for level in 0..3 {
            let key = |place: &Place, prints: &Fingerprints, i: usize| {
                let class = place.class(i);
                let name = if class.is_service {
                    String::new()
                } else {
                    place.name(i)
                };
                (
                    class.name.clone(),
                    name,
                    [prints.whole[i], prints.own[i], 0][level],
                )
            };
            let mut waiting: HashMap<_, Vec<usize>> = HashMap::new();
            for &j in new_list
                .iter()
                .rev()
                .filter(|j| matches.to_old[**j].is_none())
            {
                waiting.entry(key(new, &new_prints, j)).or_default().push(j);
            }
            if waiting.is_empty() {
                return;
            }
            for &i in old_list {
                if matches.to_new[i].is_none() {
                    let found = waiting
                        .get_mut(&key(old, &old_prints, i))
                        .and_then(Vec::pop);
                    if let Some(j) = found {
                        matches.add(i, j, queue);
                    }
                }
            }
        }
    };
    pair_up(&old.roots, &new.roots, &mut queue);
    while let Some((i, j)) = queue.pop() {
        pair_up(
            &old.instances[i].children,
            &new.instances[j].children,
            &mut queue,
        );
    }
    matches
}

/// Skips empty ids and ids that appear more than once.
fn unique_ids(place: &Place) -> HashMap<&str, usize> {
    let mut ids: HashMap<&str, Option<usize>> = HashMap::new();
    for i in 0..place.instances.len() {
        if let Some(Value::Text(id)) = place.property(i, "UniqueId") {
            if id.bytes().any(|b| b != b'0') {
                ids.entry(id)
                    .and_modify(|first| *first = None)
                    .or_insert(Some(i));
            }
        }
    }
    ids.into_iter()
        .filter_map(|(id, i)| Some((id, i?)))
        .collect()
}

type Columns<'a> = HashMap<&'a str, BTreeSet<&'a str>>;

/// The properties both files have, so that a Studio update does not make everything look new.
fn shared_columns<'a>(old: &'a Place, new: &'a Place) -> Columns<'a> {
    let names = |place: &'a Place| -> Columns<'a> {
        let classes = place.classes.iter();
        classes
            .map(|c| {
                (
                    c.name.as_str(),
                    c.properties.keys().map(String::as_str).collect(),
                )
            })
            .collect()
    };
    let new_names = names(new);
    names(old)
        .into_iter()
        .filter_map(|(class, a)| {
            Some((
                class,
                a.intersection(new_names.get(class)?).copied().collect(),
            ))
        })
        .collect()
}

/// A short number that stands for an instance's contents, for spotting exact copies.
struct Fingerprints {
    own: Vec<u64>,
    whole: Vec<u64>,
}

impl Fingerprints {
    fn of(place: &Place, shared: &Columns) -> Fingerprints {
        let none = BTreeSet::new();
        let mut hashers = vec![DefaultHasher::new(); place.instances.len()];
        let mut rows: Vec<Vec<usize>> = vec![Vec::new(); place.classes.len()];
        for (i, instance) in place.instances.iter().enumerate() {
            rows[instance.class].push(i);
        }
        for (class, members) in place.classes.iter().zip(&rows) {
            for name in shared.get(class.name.as_str()).unwrap_or(&none) {
                if NOISE.contains(name) {
                    continue;
                }
                let column = &class.properties[*name];
                for &i in members {
                    hash_value(&column[place.instances[i].row], &mut hashers[i]);
                }
            }
        }
        let own: Vec<u64> = hashers.iter().map(Hasher::finish).collect();

        let mut whole = own.clone();
        for i in place.walk(&place.roots).into_iter().rev() {
            let mut children: Vec<u64> = place.instances[i]
                .children
                .iter()
                .map(|c| whole[*c])
                .collect();
            if !children.is_empty() {
                children.sort_unstable();
                let mut hasher = DefaultHasher::new();
                (own[i], children).hash(&mut hasher);
                whole[i] = hasher.finish();
            }
        }
        Fingerprints { own, whole }
    }
}

fn hash_value(value: &Value, hasher: &mut DefaultHasher) {
    // Adding 0 turns -0 into 0, because the two are equal.
    let mut floats = |numbers: &[f32]| numbers.iter().for_each(|n| (n + 0.).to_bits().hash(hasher));
    match value {
        Value::Floats(n) => floats(n),
        Value::CFrame(n) => floats(&n[..]),
        Value::Bool(b) => b.hash(hasher),
        Value::Int(n) => n.hash(hasher),
        Value::Double(n) => (n + 0.).to_bits().hash(hasher),
        Value::Rgb(c) => c.hash(hasher),
        Value::Bytes(b) => b.hash(hasher),
        Value::Text(t) => t.hash(hasher),
        // Links are numbered differently in every file.
        Value::Ref(r) => r.is_some().hash(hasher),
        Value::Nothing => 0u8.hash(hasher),
    }
}
