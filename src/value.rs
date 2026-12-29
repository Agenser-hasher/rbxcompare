//! Property values, and how to read a whole column of them.
//! Format reference: https://dom.rojo.space/binary.html

use std::rc::Rc;

#[derive(Debug, Clone)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Double(f64),
    Floats(Box<[f32]>),
    Rgb([u8; 3]),
    Bytes(Rc<[u8]>),
    /// An index into the place's instances. None means nothing is set.
    Ref(Option<usize>),
    /// Position, then the nine rotation numbers.
    CFrame(Box<[f32; 12]>),
    Text(String),
    Nothing,
}

fn same_float(a: f32, b: f32) -> bool {
    a == b || (a.is_nan() && b.is_nan())
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        use Value::*;
        match (self, other) {
            (Bool(a), Bool(b)) => a == b,
            (Int(a), Int(b)) => a == b,
            (Double(a), Double(b)) => a == b || (a.is_nan() && b.is_nan()),
            (Floats(a), Floats(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same_float(*a, *b))
            }
            (Rgb(a), Rgb(b)) => a == b,
            (Bytes(a), Bytes(b)) => a == b,
            (Ref(a), Ref(b)) => a == b,
            (CFrame(a), CFrame(b)) => a.iter().zip(b.iter()).all(|(a, b)| same_float(*a, *b)),
            (Text(a), Text(b)) => a == b,
            (Nothing, Nothing) => true,
            _ => false,
        }
    }
}

/// Reads bytes in order and never past the end.
pub struct Reader<'a> {
    data: &'a [u8],
}

pub type Result<T> = std::result::Result<T, String>;

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data }
    }

    pub fn remaining(&self) -> usize {
        self.data.len()
    }

    pub fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        if count > self.data.len() {
            return Err("the data ends too early".into());
        }
        let (taken, rest) = self.data.split_at(count);
        self.data = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().unwrap())
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.array()?))
    }

    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_le_bytes(self.array()?))
    }

    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let length = self.u32()? as usize;
        self.take(length)
    }

    pub fn text(&mut self) -> Result<String> {
        Ok(String::from_utf8_lossy(self.bytes()?).into_owned())
    }

    /// Numbers stored with all first bytes together, then all second bytes, and so on.
    fn interleaved<const N: usize>(&mut self, count: usize) -> Result<Vec<[u8; N]>> {
        let data = self.take(count.checked_mul(N).ok_or("too many values")?)?;
        Ok((0..count)
            .map(|i| std::array::from_fn(|byte| data[byte * count + i]))
            .collect())
    }

    fn u32s(&mut self, count: usize) -> Result<Vec<u32>> {
        let raw = self.interleaved::<4>(count)?;
        Ok(raw.into_iter().map(u32::from_be_bytes).collect())
    }

    fn i32s(&mut self, count: usize) -> Result<Vec<i32>> {
        let raw = self.u32s(count)?;
        Ok(raw
            .into_iter()
            .map(|n| (n >> 1) as i32 ^ -((n & 1) as i32))
            .collect())
    }

    fn i64s(&mut self, count: usize) -> Result<Vec<i64>> {
        let raw = self.interleaved::<8>(count)?;
        Ok(raw
            .into_iter()
            .map(u64::from_be_bytes)
            .map(|n| (n >> 1) as i64 ^ -((n & 1) as i64))
            .collect())
    }

    /// Roblox keeps the sign in the last bit instead of the first.
    fn f32s(&mut self, count: usize) -> Result<Vec<f32>> {
        let raw = self.u32s(count)?;
        Ok(raw
            .into_iter()
            .map(|n| f32::from_bits(n.rotate_right(1)))
            .collect())
    }

    /// Each referent is stored as the difference from the one before it.
    pub fn referents(&mut self, count: usize) -> Result<Vec<i32>> {
        let mut last = 0i32;
        let raw = self.i32s(count)?;
        Ok(raw
            .into_iter()
            .map(|n| {
                last = last.wrapping_add(n);
                last
            })
            .collect())
    }

    /// `parts` columns of floats, joined into one value per row.
    fn float_rows(&mut self, count: usize, parts: usize) -> Result<Vec<Value>> {
        let columns = (0..parts)
            .map(|_| self.f32s(count))
            .collect::<Result<Vec<_>>>()?;
        Ok((0..count)
            .map(|i| Value::Floats(columns.iter().map(|c| c[i]).collect()))
            .collect())
    }

    fn cframes(&mut self, count: usize) -> Result<Vec<Value>> {
        let mut rotations = Vec::with_capacity(count.min(self.remaining()));
        for _ in 0..count {
            let id = self.u8()?;
            let mut rotation = [0f32; 9];
            if id == 0 {
                for number in &mut rotation {
                    *number = self.f32()?;
                }
            } else {
                rotation = basic_rotation(id).ok_or(format!("unknown rotation {id}"))?;
            }
            rotations.push(rotation);
        }
        let (x, y, z) = (self.f32s(count)?, self.f32s(count)?, self.f32s(count)?);
        Ok(rotations
            .into_iter()
            .enumerate()
            .map(|(i, r)| {
                Value::CFrame(Box::new([
                    x[i], y[i], z[i], r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7], r[8],
                ]))
            })
            .collect())
    }

    fn sequences(&mut self, count: usize, floats: usize) -> Result<Vec<Value>> {
        each(count, || {
            let points = self.u32()? as usize;
            let data = self.take(points.checked_mul(floats * 4).ok_or("too many points")?)?;
            let mut inner = Reader::new(data);
            let mut text = Vec::with_capacity(points);
            for _ in 0..points {
                let time = inner.f32()?;
                let rest = (1..floats)
                    .map(|_| inner.f32())
                    .collect::<Result<Vec<_>>>()?;
                // The last number is only worth showing when it is used.
                let shown = if rest[rest.len() - 1] == 0.0 {
                    &rest[..rest.len() - 1]
                } else {
                    &rest
                };
                text.push(format!("{time}: {}", join(shown)));
            }
            Ok(Value::Text(format!("[{}]", text.join("; "))))
        })
    }
}

fn each(count: usize, mut read: impl FnMut() -> Result<Value>) -> Result<Vec<Value>> {
    (0..count).map(|_| read()).collect()
}

fn join(numbers: &[f32]) -> String {
    numbers
        .iter()
        .map(f32::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The 24 rotations that line up with the axes are stored as one number:
/// which axis X points to, and which axis Y points to.
fn basic_rotation(id: u8) -> Option<[f32; 9]> {
    const AXES: [[f32; 3]; 6] = [
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [-1., 0., 0.],
        [0., -1., 0.],
        [0., 0., -1.],
    ];
    let id = id.checked_sub(1)? as usize;
    let (right, up) = (*AXES.get(id / 6)?, AXES[id % 6]);
    let back = [
        right[1] * up[2] - right[2] * up[1],
        right[2] * up[0] - right[0] * up[2],
        right[0] * up[1] - right[1] * up[0],
    ];
    if back == [0., 0., 0.] {
        return None; // X and Y cannot share an axis
    }
    let mut out = [0.; 9];
    for row in 0..3 {
        // Adding 0 turns -0 into 0.
        out[row * 3] = right[row] + 0.;
        out[row * 3 + 1] = up[row] + 0.;
        out[row * 3 + 2] = back[row] + 0.;
    }
    Some(out)
}

fn flags(bits: u8, names: &[&str]) -> Value {
    let on: Vec<_> = names
        .iter()
        .enumerate()
        .filter(|(i, _)| bits >> i & 1 == 1)
        .map(|(_, n)| *n)
        .collect();
    Value::Text(if on.is_empty() {
        "none".into()
    } else {
        on.join(", ")
    })
}

/// Reads `count` values of one type. `find` turns a referent into an instance index.
/// Returns None for a type this version does not know.
pub fn read_column(
    r: &mut Reader,
    kind: u8,
    count: usize,
    shared: &[Rc<[u8]>],
    find: &dyn Fn(i32) -> Option<usize>,
) -> Result<Option<Vec<Value>>> {
    // Every value takes up space, so this stops a damaged count early.
    if count > r.remaining() {
        return Err("the data ends too early".into());
    }
    let ints = |v: Vec<i32>| v.into_iter().map(|n| Value::Int(n as i64)).collect();

    Ok(Some(match kind {
        0x01 | 0x1d => each(count, || Ok(Value::Bytes(r.bytes()?.into())))?,
        0x02 => each(count, || Ok(Value::Bool(r.u8()? != 0)))?,
        0x03 => ints(r.i32s(count)?),
        0x04 => r.float_rows(count, 1)?,
        0x05 => each(count, || Ok(Value::Double(r.f64()?)))?,
        0x06 => {
            let (scale, offset) = (r.f32s(count)?, r.i32s(count)?);
            (0..count)
                .map(|i| Value::Text(format!("{}, {}", scale[i], offset[i])))
                .collect()
        }
        0x07 => {
            let (sx, sy) = (r.f32s(count)?, r.f32s(count)?);
            let (ox, oy) = (r.i32s(count)?, r.i32s(count)?);
            (0..count)
                .map(|i| {
                    Value::Text(format!(
                        "{{{}, {}}}, {{{}, {}}}",
                        sx[i], ox[i], sy[i], oy[i]
                    ))
                })
                .collect()
        }
        0x08 => each(count, || {
            Ok(Value::Floats(
                (0..6).map(|_| r.f32()).collect::<Result<_>>()?,
            ))
        })?,
        0x09 => each(count, || {
            Ok(flags(
                r.u8()?,
                &["Front", "Bottom", "Left", "Back", "Top", "Right"],
            ))
        })?,
        0x0a => each(count, || Ok(flags(r.u8()?, &["X", "Y", "Z"])))?,
        0x0b | 0x12 => r
            .u32s(count)?
            .into_iter()
            .map(|n| Value::Int(n as i64))
            .collect(),
        0x0c | 0x0e => r.float_rows(count, 3)?,
        0x0d => r.float_rows(count, 2)?,
        0x10 => r.cframes(count)?,
        0x13 => r
            .referents(count)?
            .into_iter()
            .map(|n| Value::Ref(find(n)))
            .collect(),
        0x14 => each(count, || {
            let n: [i16; 3] = [
                i16::from_le_bytes(r.array()?),
                i16::from_le_bytes(r.array()?),
                i16::from_le_bytes(r.array()?),
            ];
            Ok(Value::Text(format!("{}, {}, {}", n[0], n[1], n[2])))
        })?,
        0x15 => r.sequences(count, 3)?,
        0x16 => r.sequences(count, 5)?,
        0x17 => each(count, || Ok(Value::Floats([r.f32()?, r.f32()?].into())))?,
        0x18 => r.float_rows(count, 4)?,
        0x19 => each(count, || {
            let bits = r.u8()?;
            if bits & 1 == 0 {
                return Ok(Value::Text("default".into()));
            }
            let mut n = (0..5).map(|_| r.f32()).collect::<Result<Vec<_>>>()?;
            n.push(if bits & 2 != 0 { r.f32()? } else { 1.0 });
            Ok(Value::Text(format!(
                "density {}, friction {}, elasticity {}, friction weight {}, \
                 elasticity weight {}, acoustic absorption {}",
                n[0], n[1], n[2], n[3], n[4], n[5]
            )))
        })?,
        0x1a => {
            let (red, green, blue) = (r.take(count)?, r.take(count)?, r.take(count)?);
            (0..count)
                .map(|i| Value::Rgb([red[i], green[i], blue[i]]))
                .collect()
        }
        0x1b | 0x21 => r.i64s(count)?.into_iter().map(Value::Int).collect(),
        0x1c => r
            .u32s(count)?
            .into_iter()
            .map(|n| shared.get(n as usize).cloned().map(Value::Bytes))
            .collect::<Option<_>>()
            .ok_or("a shared string is missing")?,
        0x1e => {
            if r.u8()? != 0x10 {
                return Ok(None);
            }
            let mut values = r.cframes(count)?;
            if r.u8()? != 0x02 {
                return Ok(None);
            }
            for value in &mut values {
                if r.u8()? == 0 {
                    *value = Value::Nothing;
                }
            }
            values
        }
        0x1f => r
            .interleaved::<16>(count)?
            .into_iter()
            .map(|id| Value::Text(id.iter().map(|b| format!("{b:02x}")).collect()))
            .collect(),
        0x20 => each(count, || {
            let family = r.text()?;
            let weight = u16::from_le_bytes(r.array()?);
            let style = if r.u8()? == 0 { "" } else { " italic" };
            r.bytes()?; // a cache path that Studio fills in
            Ok(Value::Text(format!("{family} {weight}{style}")))
        })?,
        0x22 => {
            let kinds = r.i32s(count)?;
            let uri_count = r.u32()? as usize;
            let mut uris = Vec::new();
            for _ in 0..uri_count {
                uris.push(r.bytes()?);
            }
            let objects = r.u32()? as usize;
            let mut objects = r.referents(objects)?.into_iter();
            let external = r.u32()? as usize;
            r.referents(external)?;
            let mut uris = uris.into_iter();
            kinds
                .into_iter()
                .map(|kind| match kind {
                    1 => uris.next().map(|u| Value::Bytes(u.into())),
                    2 => objects.next().map(|n| Value::Ref(find(n))),
                    _ => Some(Value::Nothing),
                })
                .collect::<Option<_>>()
                .ok_or("a content value is missing")?
        }
        0x23 => each(count, || {
            let bits = r.u8()?;
            let mut out: Vec<u8> = Vec::new();
            if bits & 1 != 0 {
                out.extend_from_slice(r.bytes()?);
            }
            if bits & 2 != 0 {
                let entries = i64::from_le_bytes(r.array()?);
                let mut map = std::collections::BTreeMap::new();
                for _ in 0..entries {
                    let (key, data) = (r.bytes()?, r.bytes()?);
                    map.entry(key).or_insert(data);
                }
                for (key, data) in map {
                    for part in [key, data] {
                        out.extend_from_slice(&(part.len() as u32).to_le_bytes());
                        out.extend_from_slice(part);
                    }
                }
            }
            Ok(Value::Bytes(out.into()))
        })?,
        _ => return Ok(None),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(kind: u8, count: usize, data: &[u8]) -> Vec<Value> {
        let mut r = Reader::new(data);
        let find = |n: i32| usize::try_from(n).ok();
        let values = read_column(&mut r, kind, count, &[], &find)
            .unwrap()
            .unwrap();
        assert_eq!(r.remaining(), 0, "every byte should be used");
        values
    }

    // The byte strings below are the worked examples from the format documentation.

    #[test]
    fn numbers_and_vectors() {
        let color = [
            0x7f, 0, 0, 0, 0x7e, 0x69, 0x69, 0x6a, 0x7b, 0x41, 0x41, 0x42,
        ];
        assert_eq!(
            read(0x0c, 1, &color),
            [Value::Floats([1.0, 180. / 255., 20. / 255.].into())]
        );

        let vectors = [
            0x7f, 0x7f, 0, 0, 0, 0, 0, 1, 0x80, 0x80, 0, 0, 0, 0, 0, 1, 0x80, 0x80, 0x80, 0x80, 0,
            0, 0, 1,
        ];
        assert_eq!(
            read(0x0e, 2, &vectors),
            [
                Value::Floats([1., 2., 3.].into()),
                Value::Floats([-1., -2., -3.].into())
            ]
        );
        assert_eq!(
            read(0x0b, 3, &[0, 0, 0, 0, 0, 0, 3, 0, 3, 0xec, 0x25, 0xf2])[0],
            Value::Int(1004)
        );
    }

    #[test]
    fn udim2_and_flags() {
        let udim2 = [
            0x7e, 0x80, 0, 0, 0x7f, 0x80, 0, 1, 0, 0, 0, 0x3b, 0, 0, 0, 0x78,
        ];
        assert_eq!(
            read(0x07, 1, &udim2),
            [Value::Text("{0.75, -30}, {-1.5, 60}".into())]
        );
        assert_eq!(
            read(0x09, 3, &[0x01, 0x18, 0x26]),
            ["Front", "Back, Top", "Bottom, Left, Right"].map(|s| Value::Text(s.into()))
        );
    }

    #[test]
    fn optional_cframe() {
        let mut data = vec![0x10, 0x0a, 0x02];
        data.extend([0; 16]);
        data.extend([0x7f, 0, 0, 0, 0, 0, 0, 0, 0x02, 1, 0]);
        let values = read(0x1e, 2, &data);
        assert_eq!(
            values[0],
            Value::CFrame(Box::new([0., 0., 1., 0., -1., 0., 1., 0., 0., 0., 0., 1.]))
        );
        assert_eq!(values[1], Value::Nothing);
    }

    #[test]
    fn there_are_24_basic_rotations() {
        assert_eq!(
            (0..=255).filter(|id| basic_rotation(*id).is_some()).count(),
            24
        );
        assert_eq!(
            basic_rotation(2),
            Some([1., 0., 0., 0., 1., 0., 0., 0., 1.])
        );
    }

    #[test]
    fn a_huge_count_fails_instead_of_filling_memory() {
        let mut r = Reader::new(&[0; 8]);
        assert!(read_column(&mut r, 0x03, usize::MAX, &[], &|_| None).is_err());
    }
}
