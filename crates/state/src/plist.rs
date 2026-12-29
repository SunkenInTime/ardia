use std::cell::Cell;
use std::collections::BTreeMap;

pub const COCOA_EPOCH_SECONDS: f64 = 978_307_200.0;
const MAX_DEPTH: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub enum Plist {
    Dict(BTreeMap<String, Plist>),
    Array(Vec<Plist>),
    String(String),
    Int(i64),
    Real(f64),
    Bool(bool),
    Date(f64),
    Data(Vec<u8>),
    Null,
}

impl Plist {
    pub fn get(&self, key: &str) -> Option<&Plist> {
        match self {
            Plist::Dict(map) => map.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Plist::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> &[Plist] {
        match self {
            Plist::Array(items) => items,
            _ => &[],
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Plist::Int(n) => Some(*n),
            Plist::Real(n) => Some(*n as i64),
            _ => None,
        }
    }

    pub fn unix_ms(&self) -> Option<f64> {
        match self {
            Plist::Date(seconds) => Some((seconds + COCOA_EPOCH_SECONDS) * 1000.0),
            _ => None,
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    offsets: Vec<usize>,
    ref_size: usize,
    budget: Cell<usize>,
}

fn be(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() || bytes.len() > 8 {
        return None;
    }
    Some(bytes.iter().fold(0u64, |acc, b| (acc << 8) | u64::from(*b)))
}

fn decode_budget(len: usize) -> usize {
    len.saturating_mul(64).saturating_add(1 << 20)
}

impl<'a> Reader<'a> {
    fn open(bytes: &'a [u8]) -> Option<(Reader<'a>, usize)> {
        if !bytes.starts_with(b"bplist00") || bytes.len() < 8 + 32 {
            return None;
        }
        let trailer = &bytes[bytes.len() - 32..];
        let offset_size = usize::from(trailer[6]);
        let ref_size = usize::from(trailer[7]);
        let count = usize::try_from(be(&trailer[8..16])?).ok()?;
        let top = usize::try_from(be(&trailer[16..24])?).ok()?;
        let table = usize::try_from(be(&trailer[24..32])?).ok()?;
        if offset_size == 0
            || offset_size > 8
            || ref_size == 0
            || ref_size > 8
            || count == 0
            || count > bytes.len()
            || top >= count
        {
            return None;
        }
        let end = table.checked_add(count.checked_mul(offset_size)?)?;
        let table_bytes = bytes.get(table..end)?;
        let mut offsets = Vec::with_capacity(count);
        for entry in table_bytes.chunks_exact(offset_size) {
            let offset = usize::try_from(be(entry)?).ok()?;
            if offset >= bytes.len() {
                return None;
            }
            offsets.push(offset);
        }
        let reader = Reader {
            bytes,
            offsets,
            ref_size,
            budget: Cell::new(decode_budget(bytes.len())),
        };
        Some((reader, top))
    }

    fn spend(&self, cost: usize) -> Option<()> {
        let left = self.budget.get().checked_sub(cost.max(1))?;
        self.budget.set(left);
        Some(())
    }

    fn slice(&self, start: usize, len: usize) -> Option<&[u8]> {
        self.bytes.get(start..start.checked_add(len)?)
    }

    fn length(&self, marker: u8, at: usize) -> Option<(usize, usize)> {
        let low = usize::from(marker & 0x0F);
        let next = at.checked_add(1)?;
        if low != 0x0F {
            return Some((low, next));
        }
        let int_marker = *self.bytes.get(next)?;
        if int_marker & 0xF0 != 0x10 {
            return None;
        }
        let size = 1usize << (int_marker & 0x0F);
        let from = next.checked_add(1)?;
        let value = usize::try_from(be(self.slice(from, size)?)?).ok()?;
        Some((value, from.checked_add(size)?))
    }

    fn reference(&self, start: usize, slot: usize) -> Option<usize> {
        let at = start.checked_add(slot.checked_mul(self.ref_size)?)?;
        usize::try_from(be(self.slice(at, self.ref_size)?)?).ok()
    }

    fn string(&self, index: usize) -> Option<String> {
        let at = *self.offsets.get(index)?;
        match *self.bytes.get(at)? >> 4 {
            0x5 | 0x6 => match self.object(index, MAX_DEPTH)? {
                Plist::String(text) => Some(text),
                _ => None,
            },
            _ => None,
        }
    }

    fn object(&self, index: usize, depth: usize) -> Option<Plist> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.spend(1)?;
        let at = *self.offsets.get(index)?;
        let marker = *self.bytes.get(at)?;
        let after = at.checked_add(1)?;
        Some(match marker >> 4 {
            0x0 => match marker {
                0x08 => Plist::Bool(false),
                0x09 => Plist::Bool(true),
                _ => Plist::Null,
            },
            0x1 => {
                let size = 1usize << (marker & 0x0F);
                Plist::Int(be(self.slice(after, size)?)? as i64)
            }
            0x2 => {
                let size = 1usize << (marker & 0x0F);
                let raw = self.slice(after, size)?;
                match size {
                    4 => Plist::Real(f64::from(f32::from_be_bytes(raw.try_into().ok()?))),
                    8 => Plist::Real(f64::from_be_bytes(raw.try_into().ok()?)),
                    _ => return None,
                }
            }
            0x3 => Plist::Date(f64::from_be_bytes(self.slice(after, 8)?.try_into().ok()?)),
            0x4 => {
                let (len, start) = self.length(marker, at)?;
                self.spend(len)?;
                Plist::Data(self.slice(start, len)?.to_vec())
            }
            0x5 => {
                let (len, start) = self.length(marker, at)?;
                self.spend(len)?;
                Plist::String(
                    self.slice(start, len)?
                        .iter()
                        .map(|b| char::from(*b))
                        .collect(),
                )
            }
            0x6 => {
                let (len, start) = self.length(marker, at)?;
                let bytes = len.checked_mul(2)?;
                self.spend(bytes)?;
                let raw = self.slice(start, bytes)?;
                let units: Vec<u16> = raw
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                Plist::String(String::from_utf16_lossy(&units))
            }
            0x8 => {
                let size = usize::from(marker & 0x0F) + 1;
                Plist::Int(be(self.slice(after, size)?)? as i64)
            }
            0xA => {
                let (len, start) = self.length(marker, at)?;
                self.spend(len)?;
                let mut items = Vec::with_capacity(len.min(4096));
                for slot in 0..len {
                    let child = self.reference(start, slot)?;
                    items.push(self.object(child, depth + 1)?);
                }
                Plist::Array(items)
            }
            0xD => {
                let (len, start) = self.length(marker, at)?;
                self.spend(len)?;
                let mut map = BTreeMap::new();
                for slot in 0..len {
                    let key = self.reference(start, slot)?;
                    let value = self.reference(start, len.checked_add(slot)?)?;
                    let Plist::String(key) = self.object(key, depth + 1)? else {
                        return None;
                    };
                    map.insert(key, self.object(value, depth + 1)?);
                }
                Plist::Dict(map)
            }
            _ => return None,
        })
    }
}

pub fn parse_binary(bytes: &[u8]) -> Option<Plist> {
    let (reader, top) = Reader::open(bytes)?;
    reader.object(top, 0)
}

pub fn root_string(bytes: &[u8], key: &str) -> Option<String> {
    let (reader, top) = Reader::open(bytes)?;
    let at = *reader.offsets.get(top)?;
    let marker = *bytes.get(at)?;
    if marker >> 4 != 0xD {
        return None;
    }
    let (len, start) = reader.length(marker, at)?;
    for slot in 0..len {
        let named = reader.reference(start, slot)?;
        if reader.string(named).as_deref() == Some(key) {
            let value = reader.reference(start, len.checked_add(slot)?)?;
            return reader.string(value);
        }
    }
    None
}
