//! Binary serialization helpers for label lists and property maps.

use std::collections::BTreeMap;

use bytes::{Buf, BufMut, BytesMut};
use ergo_core::{ErgoError, LabelId, PropKeyId, Result, Value};

/// Encodes a sorted, deduplicated slice of label IDs.
#[must_use]
pub fn encode_labels(labels: &[LabelId]) -> Vec<u8> {
    if labels.is_empty() {
        return Vec::new();
    }
    let mut buf = BytesMut::with_capacity(4 + labels.len() * 4);
    buf.put_u32_le(labels.len() as u32);
    for label in labels {
        buf.put_u32_le(label.get());
    }
    buf.to_vec()
}

/// Decodes a label ID list.
pub fn decode_labels(bytes: &[u8]) -> Result<Vec<LabelId>> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut cursor = bytes;
    if cursor.remaining() < 4 {
        return Err(ErgoError::Corruption("truncated label list count".into()));
    }
    let count = cursor.get_u32_le() as usize;
    if count > cursor.remaining() / 4 {
        return Err(ErgoError::Corruption(format!(
            "label count {count} exceeds remaining {} bytes",
            cursor.remaining()
        )));
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let raw = cursor.get_u32_le();
        let id = LabelId::from_raw(raw)
            .ok_or_else(|| ErgoError::Corruption("encountered invalid LabelId(0)".into()))?;
        out.push(id);
    }
    if cursor.has_remaining() {
        return Err(ErgoError::Corruption(
            "trailing bytes after encoded label list".into(),
        ));
    }
    Ok(out)
}

/// Encodes a property map keyed by interned [`PropKeyId`].
pub fn encode_properties(props: &BTreeMap<PropKeyId, Value>) -> Result<Vec<u8>> {
    if props.is_empty() {
        return Ok(Vec::new());
    }
    let count = u32::try_from(props.len())
        .map_err(|_| ErgoError::InvalidValue("property map exceeds u32 entry limit".into()))?;
    let mut buf = BytesMut::new();
    buf.put_u32_le(count);
    for (k, v) in props {
        buf.put_u32_le(k.get());
        v.encode(&mut buf)?;
    }
    Ok(buf.to_vec())
}

/// Decodes a property map keyed by interned [`PropKeyId`].
pub fn decode_properties(bytes: &[u8]) -> Result<BTreeMap<PropKeyId, Value>> {
    if bytes.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut cursor = bytes;
    if cursor.remaining() < 4 {
        return Err(ErgoError::Corruption("truncated property map count".into()));
    }
    let count = cursor.get_u32_le() as usize;
    if count > cursor.remaining() / 5 {
        return Err(ErgoError::Corruption(format!(
            "property count {count} exceeds remaining {} bytes",
            cursor.remaining()
        )));
    }
    let mut map = BTreeMap::new();
    for _ in 0..count {
        if cursor.remaining() < 4 {
            return Err(ErgoError::Corruption("truncated property key id".into()));
        }
        let raw_key = cursor.get_u32_le();
        let key_id = PropKeyId::from_raw(raw_key)
            .ok_or_else(|| ErgoError::Corruption("encountered invalid PropKeyId(0)".into()))?;
        let value = Value::decode(&mut cursor)?;
        map.insert(key_id, value);
    }
    if cursor.has_remaining() {
        return Err(ErgoError::Corruption(
            "trailing bytes after encoded property map".into(),
        ));
    }
    Ok(map)
}
