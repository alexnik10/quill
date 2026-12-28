//! QUILL: finds the header fields of a message without decoding them, so that
//! one whose code is unknown is stepped over (RUSTSEC-2026-0724).
//!
//! zvariant counts the containers of a whole header against the limits of one
//! signature, 32 structures and 32 arrays, so it refuses values that a bus
//! passes on. Here only the total counts, which the specification limits to 64
//! and which bounds the recursion.
//!
//! What is checked is what zvariant checks: padding, lengths, UTF-8, booleans
//! and signatures. As there, the text of a `g` or `o` value is not, nor the 0
//! after a string. The index of a file descriptor is not looked up: it means
//! nothing to who does not know the field.

use zvariant::{Endian, Signature, serialized::Format};

use super::{FieldCode, header::MIN_MESSAGE_SIZE};
use crate::{Error, Result};

/// The containers a value can be in, the list of fields and the field itself
/// among them.
const MAX_DEPTH: usize = 64;

/// Where the fields with a known code lie in `message`, whose list of fields
/// is `len` bytes long.
pub(crate) fn known_fields(
    message: &[u8],
    len: usize,
    endian: Endian,
) -> Result<Vec<std::ops::Range<usize>>> {
    let walk = || {
        let bytes = message.get(..MIN_MESSAGE_SIZE.checked_add(len)?)?;
        let mut known = Vec::with_capacity(8);
        let mut pos = MIN_MESSAGE_SIZE;
        while pos < bytes.len() {
            let start = padded(bytes, pos, 8)?;
            let code = *bytes.get(start)?;
            pos = variant(bytes, start + 1, endian, 2)?;
            match code {
                0 => return None,
                code if code <= FieldCode::UnixFDs as u8 => known.push(start..pos),
                _ => (),
            }
        }
        Some(known)
    };
    walk().ok_or(Error::InvalidField)
}

/// The end of the variant at `pos`, which is in `depth` containers.
fn variant(bytes: &[u8], pos: usize, endian: Endian, depth: usize) -> Option<usize> {
    let start = pos + 1;
    let end = start + usize::from(*bytes.get(pos)?);
    let signature = Signature::from_bytes(bytes.get(start..end)?).ok()?;
    // D-Bus has no "maybe" type. zvariant reads one when its `gvariant` feature
    // is on, and `Signature::alignment` panics for it.
    if signature.contains_maybe() {
        return None;
    }
    // The 0 after the signature.
    value(bytes, end + 1, &signature, endian, depth + 1)
}

/// The end of the value of this signature at `pos`, in `depth` containers.
fn value(
    bytes: &[u8],
    pos: usize,
    signature: &Signature,
    endian: Endian,
    depth: usize,
) -> Option<usize> {
    if depth > MAX_DEPTH {
        return None;
    }
    let pos = padded(bytes, pos, signature.alignment(Format::DBus))?;
    match signature {
        Signature::Str | Signature::ObjectPath => text(bytes, pos + 4, number(bytes, pos, endian)?),
        Signature::Signature => text(bytes, pos + 1, usize::from(*bytes.get(pos)?)),
        Signature::Variant => variant(bytes, pos, endian, depth),
        Signature::Structure(fields) => fields.iter().try_fold(pos, |pos, field| {
            value(bytes, pos, field, endian, depth + 1)
        }),
        Signature::Array(child) => {
            let (start, end) = array(bytes, pos, child.alignment(Format::DBus), endian)?;
            // The specification's limit is not for numbers and booleans in one.
            if let Some(size) = plain(child) {
                return (end - start).is_multiple_of(size).then_some(end);
            }
            let elements = bytes.get(..end)?;
            let inside = depth + usize::from(**child != Signature::Bool);
            let mut pos = start;
            while pos < end {
                pos = value(elements, pos, child, endian, inside).filter(|next| *next > pos)?;
            }
            Some(end)
        }
        Signature::Dict { key, value: of } => {
            let (start, end) = array(bytes, pos, 8, endian)?;
            let entries = bytes.get(..end)?;
            let mut pos = start;
            while pos < end {
                // The dictionary and the entry.
                pos = padded(entries, pos, 8)?;
                pos = value(entries, pos, key, endian, depth + 2)?;
                pos = value(entries, pos, of, endian, depth + 2)?;
            }
            Some(end)
        }
        Signature::Bool => (number(bytes, pos, endian)? <= 1).then_some(pos + 4),
        signature => {
            let end = pos + plain(signature)?;
            bytes.get(pos..end)?;
            Some(end)
        }
    }
}

/// The size of a value that is right whatever its bytes are.
fn plain(signature: &Signature) -> Option<usize> {
    match signature {
        Signature::U8 => Some(1),
        Signature::I16 | Signature::U16 => Some(2),
        Signature::I32 | Signature::U32 => Some(4),
        #[cfg(unix)]
        Signature::Fd => Some(4),
        Signature::I64 | Signature::U64 | Signature::F64 => Some(8),
        _ => None,
    }
}

/// `pos` after the padding to `alignment`, whose bytes must be 0.
fn padded(bytes: &[u8], pos: usize, alignment: usize) -> Option<usize> {
    let end = pos.next_multiple_of(alignment);
    let padding = bytes.get(pos..end)?;
    padding.iter().all(|byte| *byte == 0).then_some(end)
}

fn number(bytes: &[u8], pos: usize, endian: Endian) -> Option<usize> {
    let number = endian.read_u32(bytes.get(pos..pos + 4)?);
    usize::try_from(number).ok()
}

/// The end of a string of `len` bytes at `pos`, with the 0 after it.
fn text(bytes: &[u8], pos: usize, len: usize) -> Option<usize> {
    let end = pos.checked_add(len)?;
    let text = bytes.get(pos..end)?;
    let valid = !text.contains(&0) && std::str::from_utf8(text).is_ok();
    (valid && end < bytes.len()).then_some(end + 1)
}

/// Where the elements of the array at `pos` start and end.
fn array(bytes: &[u8], pos: usize, alignment: usize, endian: Endian) -> Option<(usize, usize)> {
    let start = padded(bytes, pos + 4, alignment)?;
    let end = start.checked_add(number(bytes, pos, endian)?)?;
    (end <= bytes.len()).then_some((start, end))
}
