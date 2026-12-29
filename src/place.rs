//! Turns a .rbxl or .rbxm file into a tree of instances.

use crate::compress::decompress;
use crate::value::{read_column, Reader, Result, Value};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// All instances of one class. Roblox stores each property as one column for the whole class.
pub struct Class {
    pub name: String,
    pub is_service: bool,
    pub properties: BTreeMap<String, Vec<Value>>,
}

pub struct Instance {
    pub class: usize,
    pub row: usize,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
}

pub struct Place {
    pub classes: Vec<Class>,
    pub instances: Vec<Instance>,
    pub roots: Vec<usize>,
    /// Things that could not be read and so were not compared.
    pub warnings: Vec<String>,
}

const MAGIC: &[u8] = b"<roblox!\x89\xff\r\n\x1a\n";

impl Place {
    pub fn parse(file: &[u8]) -> Result<Place> {
        if !file.starts_with(MAGIC) {
            return Err(if file.starts_with(b"<roblox") {
                "this is an XML file (.rbxlx or .rbxmx). Save it as .rbxl or .rbxm in Studio first"
            } else {
                "this is not a Roblox place or model file"
            }
            .into());
        }
        let mut r = Reader::new(&file[MAGIC.len()..]);
        let version = r.take(2)?;
        if version != [0, 0] {
            return Err("this file uses a newer format than rbxcompare knows".into());
        }
        r.take(16)?; // counts that the chunks repeat

        let mut chunks = Vec::new();
        loop {
            let name: [u8; 4] = r.take(4)?.try_into().unwrap();
            let (packed, size) = (r.u32()? as usize, r.u32()? as usize);
            r.take(4)?;
            let data = r.take(if packed == 0 { size } else { packed })?;
            if &name == b"END\0" {
                break;
            }
            let label = String::from_utf8_lossy(&name).into_owned();
            chunks.push((
                name,
                if packed == 0 {
                    data.to_vec()
                } else {
                    decompress(data, size).map_err(|e| format!("{label} chunk: {e}"))?
                },
            ));
        }

        let mut place = Place {
            classes: vec![],
            instances: vec![],
            roots: vec![],
            warnings: vec![],
        };
        let mut shared: Vec<Rc<[u8]>> = Vec::new();
        let mut class_ids: HashMap<u32, usize> = HashMap::new();
        let mut members: Vec<usize> = Vec::new(); // how many instances each class has
        let mut by_referent: HashMap<i32, usize> = HashMap::new();

        for (name, data) in &chunks {
            let mut r = Reader::new(data);
            match name {
                b"SSTR" => {
                    r.u32()?;
                    for _ in 0..r.u32()? {
                        r.take(16)?;
                        shared.push(r.bytes()?.into());
                    }
                }
                b"INST" => {
                    let id = r.u32()?;
                    let name = r.text()?;
                    let is_service = r.u8()? != 0;
                    let count = r.u32()? as usize;
                    let class = place.classes.len();
                    for (row, referent) in r.referents(count)?.into_iter().enumerate() {
                        if by_referent
                            .insert(referent, place.instances.len())
                            .is_some()
                        {
                            return Err("two instances share the same id".into());
                        }
                        place.instances.push(Instance {
                            class,
                            row,
                            parent: None,
                            children: vec![],
                        });
                    }
                    if class_ids.insert(id, class).is_some() {
                        return Err("two classes share the same id".into());
                    }
                    members.push(count);
                    place.classes.push(Class {
                        name,
                        is_service,
                        properties: BTreeMap::new(),
                    });
                }
                _ => {}
            }
        }

        let find = |referent: i32| by_referent.get(&referent).copied();

        for (name, data) in &chunks {
            let mut r = Reader::new(data);
            match name {
                b"PROP" => {
                    let class = *class_ids.get(&r.u32()?).ok_or("a property has no class")?;
                    let property = r.text()?;
                    if r.remaining() == 0 {
                        continue; // Roblox writes some empty property chunks
                    }
                    let kind = r.u8()?;
                    let result = read_column(&mut r, kind, members[class], &shared, &find);
                    let class = &mut place.classes[class];
                    let problem = match result {
                        Ok(Some(values)) if r.remaining() == 0 => {
                            class.properties.insert(property, values);
                            continue;
                        }
                        Ok(Some(_)) => "has unexpected extra data".to_string(),
                        Ok(None) => format!("has type {kind:#04x}, which rbxcompare does not know"),
                        Err(e) => format!("could not be read: {e}"),
                    };
                    place
                        .warnings
                        .push(format!("{}.{property} {problem}", class.name));
                }
                b"PRNT" => {
                    r.u8()?;
                    let count = r.u32()? as usize;
                    let children = r.referents(count)?;
                    let parents = r.referents(count)?;
                    for (child, parent) in children.into_iter().zip(parents) {
                        let child = find(child).ok_or("the tree mentions a missing instance")?;
                        match find(parent) {
                            Some(parent) => {
                                place.instances[child].parent = Some(parent);
                                place.instances[parent].children.push(child);
                            }
                            None => place.roots.push(child),
                        }
                    }
                }
                _ => {}
            }
        }

        let reachable = place.walk(&place.roots).len();
        if reachable != place.instances.len() {
            return Err("the instance tree is damaged".into());
        }
        Ok(place)
    }

    /// The given instances and everything inside them, parents before children.
    pub fn walk(&self, from: &[usize]) -> Vec<usize> {
        let mut seen = vec![false; self.instances.len()];
        let mut stack: Vec<usize> = from.iter().rev().copied().collect();
        let mut order = Vec::new();
        while let Some(i) = stack.pop() {
            if !std::mem::replace(&mut seen[i], true) {
                order.push(i);
                stack.extend(self.instances[i].children.iter().rev());
            }
        }
        order
    }

    pub fn class(&self, i: usize) -> &Class {
        &self.classes[self.instances[i].class]
    }

    pub fn property(&self, i: usize, name: &str) -> Option<&Value> {
        Some(&self.class(i).properties.get(name)?[self.instances[i].row])
    }

    pub fn name(&self, i: usize) -> String {
        match self.property(i, "Name") {
            Some(Value::Bytes(name)) => String::from_utf8_lossy(name).into_owned(),
            _ => self.class(i).name.clone(),
        }
    }

    /// For example Workspace.Map.Tree
    pub fn path(&self, i: usize) -> String {
        let mut names = vec![self.name(i)];
        let mut at = i;
        while let Some(parent) = self.instances[at].parent {
            names.push(self.name(parent));
            at = parent;
        }
        names.reverse();
        names.join(".")
    }
}
