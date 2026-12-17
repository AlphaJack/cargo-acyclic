//! Reads the occurrences of a [SCIP](https://github.com/sourcegraph/scip) index, which is Protocol Buffers.

use std::cmp::Reverse;

use super::symbol::Symbol;

/// Start line, start column, end line, end column.
pub(crate) type Range = [u64; 4];

/// `S`: the symbol, as SCIP writes it or parsed.
#[derive(Clone)]
pub(crate) struct Occurrence<S = Symbol> {
    pub(crate) range: Range,
    /// Without the scheme, the package and its version: `engine/Engine#due().`.
    pub(crate) symbol: S,
    pub(crate) definition: bool,
    /// Of a definition: the whole item, body included.
    pub(crate) enclosing: Option<Range>,
    pub(crate) place: Place,
    /// A C function declared in an `extern` block: no module owns it.
    pub(crate) foreign: bool,
}

/// Where in the source an occurrence is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// Outside any function and any field: in a bound, a type alias or a constant's type.
    Outside,
    /// In the type of a field or of a variant's field, which owns what it names.
    Field,
    /// Outside any function, behind a pointer that owns nothing: `&`, `*const`, `*mut` or `Weak`. `Rc` and `Arc` own.
    Pointer,
    /// In a function's signature: its parameters, return type and bounds.
    Signature,
    /// In a function's body, with the signatures of the functions inside it.
    Body,
}

/// Where a range starts, as (line, column).
pub(crate) const fn start(r: Range) -> (u64, u64) {
    let [line, column, ..] = r;
    (line, column)
}

/// Where a range ends, as (line, column).
pub(crate) const fn end(r: Range) -> (u64, u64) {
    let [.., line, column] = r;
    (line, column)
}

pub(crate) fn contains(outer: Range, inner: Range) -> bool {
    start(outer) <= start(inner) && end(inner) <= end(outer)
}

/// The ranges that no other contains, each with what it carries, by where they start: each starts and ends after the
/// one before. Any range that contains a place lies inside one of them, which then contains the place too.
pub(crate) struct Outermost<T>(Vec<(Range, T)>);

impl<T> Outermost<T> {
    /// Of equal ranges, the first stays.
    pub(crate) fn new(mut ranges: Vec<(Range, T)>) -> Self {
        ranges.sort_by_key(|(r, _)| (start(*r), Reverse(end(*r))));
        let mut outermost: Vec<(Range, T)> = Vec::new();
        for (range, value) in ranges {
            if !outermost.last().is_some_and(|(last, _)| contains(*last, range)) {
                outermost.push((range, value));
            }
        }
        Self(outermost)
    }

    /// What the outermost range around `range` carries: of those around it, the one that starts first.
    pub(crate) fn around(&self, range: Range) -> Option<&T> {
        let first = self.0.partition_point(|(r, _)| end(*r) < end(range));
        self.0.get(first).filter(|(r, _)| contains(*r, range)).map(|(_, value)| value)
    }
}

/// A file of the index.
#[derive(Clone)]
pub(crate) struct Document<S = Symbol> {
    /// From the workspace's folder: `runtime/src/auth.rs`.
    pub(crate) path: String,
    pub(crate) occurrences: Vec<Occurrence<S>>,
}

/// The files of a SCIP index.
pub(crate) fn documents(index: &[u8]) -> Vec<Document<String>> {
    let documents = fields(index).filter_map(|field| if let (2, Value::Bytes(d)) = field { Some(d) } else { None });
    documents
        .map(|document| {
            let (mut path, mut occurrences) = (String::new(), Vec::new());
            for field in fields(document) {
                match field {
                    (1, Value::Bytes(p)) => path = String::from_utf8_lossy(p).replace('\\', "/"),
                    (2, Value::Bytes(o)) => occurrences.extend(occurrence(o)),
                    _ => {}
                }
            }
            Document { path, occurrences }
        })
        .collect()
}

/// The fields of SCIP's `Occurrence` read here (`scip.proto`).
mod occurrence_field {
    pub(super) const RANGE: u64 = 1;
    pub(super) const SYMBOL: u64 = 2;
    pub(super) const SYMBOL_ROLES: u64 = 3;
    pub(super) const ENCLOSING_RANGE: u64 = 7;
}

/// Protobuf's wire format: a key is a field number above three bits of wire type; a varint carries seven bits a byte,
/// the top one saying another follows.
mod wire {
    pub(super) const TYPE_BITS: u32 = 3;
    pub(super) const TYPE_MASK: u64 = (1 << TYPE_BITS) - 1;
    pub(super) const VARINT: u64 = 0;
    pub(super) const FIXED64: u64 = 1;
    pub(super) const LEN: u64 = 2;
    pub(super) const FIXED32: u64 = 5;
    pub(super) const VARINT_BITS: usize = 7;
    pub(super) const VARINT_VALUE: u8 = 0x7f;
    pub(super) const VARINT_MORE: u8 = 0x80;
}

fn occurrence(bytes: &[u8]) -> Option<Occurrence<String>> {
    use occurrence_field::{ENCLOSING_RANGE, RANGE, SYMBOL, SYMBOL_ROLES};
    let (mut range, mut symbol, mut definition, mut enclosing) = (None, String::new(), false, None);
    for field in fields(bytes) {
        match field {
            (RANGE, Value::Bytes(r)) => range = self::range(r),
            (SYMBOL, Value::Bytes(s)) => symbol = String::from_utf8_lossy(s).into_owned(),
            // The `Definition` bit of `symbol_roles`.
            (SYMBOL_ROLES, Value::Int(roles)) => definition = roles & 1 == 1,
            (ENCLOSING_RANGE, Value::Bytes(r)) => enclosing = self::range(r),
            _ => {}
        }
    }
    Some(Occurrence { range: range?, symbol, definition, enclosing, place: Place::Outside, foreign: false })
}

/// From `[line, column, end column]` on one line, else `[line, column, end line, end column]`.
fn range(mut packed: &[u8]) -> Option<Range> {
    let mut values = Vec::new();
    while !packed.is_empty() {
        values.push(varint(&mut packed)?);
    }
    match values[..] {
        [line, start, end] => Some([line, start, line, end]),
        [line, start, end_line, end] => Some([line, start, end_line, end]),
        _ => None,
    }
}

enum Value<'b> {
    Int(u64),
    Bytes(&'b [u8]),
}

/// A message's field numbers and values, until the bytes end or stop making sense. Fixed-size numbers,
/// which SCIP does not use, are skipped.
fn fields(mut bytes: &[u8]) -> impl Iterator<Item = (u64, Value<'_>)> {
    std::iter::from_fn(move || {
        loop {
            let key = varint(&mut bytes)?;
            let (number, kind) = (key >> wire::TYPE_BITS, key & wire::TYPE_MASK);
            let size = match kind {
                wire::VARINT => return Some((number, Value::Int(varint(&mut bytes)?))),
                wire::FIXED64 => size_of::<u64>(),
                wire::LEN => usize::try_from(varint(&mut bytes)?).ok()?,
                wire::FIXED32 => size_of::<u32>(),
                _ => return None,
            };
            let (value, rest) = bytes.split_at_checked(size)?;
            bytes = rest;
            if kind == wire::LEN {
                return Some((number, Value::Bytes(value)));
            }
        }
    })
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..u64::BITS).step_by(wire::VARINT_BITS) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(byte & wire::VARINT_VALUE) << shift;
        if byte < wire::VARINT_MORE {
            return Some(value);
        }
    }
    None
}
