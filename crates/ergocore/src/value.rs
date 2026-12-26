//! Native 12-variant property value system with canonical total ordering, hashing,
//! and bounded binary encoding/decoding.
//!
//! ## Float Canonicalization
//! For deterministic storage, indexing, `ORDER BY`, and `DISTINCT` semantics,
//! `Value` treats `-0.0 == +0.0` and canonicalizes all `NaN` bit patterns to a single
//! quiet `NaN` that sorts after `+Infinity`. The same canonicalization applies element-wise
//! to `Value::Vector` (`f32`). Query expression evaluators can apply IEEE-754 comparison
//! rules separately where required.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use bytes::{Buf, BufMut, BytesMut};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{ErgoError, Result};

/// Maximum nesting depth allowed when decoding `LIST` or `MAP` values.
pub const MAX_VALUE_DEPTH: usize = 64;

/// Maximum serialized byte size allowed for a single encoded value (`64 MiB`).
pub const MAX_ENCODED_VALUE_BYTES: usize = 64 * 1024 * 1024;

/// Canonical quiet `NaN` bit pattern for `f64`.
const CANONICAL_F64_NAN_BITS: u64 = 0x7ff8_0000_0000_0000;

/// Canonical quiet `NaN` bit pattern for `f32`.
const CANONICAL_F32_NAN_BITS: u32 = 0x7fc0_0000;

const TAG_NULL: u8 = 0;
const TAG_BOOL_FALSE: u8 = 1;
const TAG_BOOL_TRUE: u8 = 2;
const TAG_INT: u8 = 3;
const TAG_FLOAT: u8 = 4;
const TAG_STRING: u8 = 5;
const TAG_BYTES: u8 = 6;
const TAG_DATE: u8 = 7;
const TAG_DATETIME: u8 = 8;
const TAG_DURATION: u8 = 9;
const TAG_LIST: u8 = 10;
const TAG_MAP: u8 = 11;
const TAG_VECTOR: u8 = 12;

/// Native typed property value in ErgoDB.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Value {
    /// Absence of a value.
    Null,
    /// Boolean value.
    Bool(bool),
    /// Signed 64-bit integer.
    Int(i64),
    /// IEEE-754 64-bit floating point number (canonicalized for `Eq`/`Ord`/`Hash`).
    Float(f64),
    /// Immutable UTF-8 string shared via `Arc` to avoid large-payload cloning.
    String(Arc<str>),
    /// Immutable byte sequence shared via `Arc`.
    Bytes(Arc<[u8]>),
    /// Calendar date without timezone.
    Date(NaiveDate),
    /// UTC timestamp.
    DateTime(DateTime<Utc>),
    /// Signed duration in nanoseconds (covers roughly ±292 years).
    Duration(i64),
    /// Ordered list of heterogeneous values.
    List(Vec<Value>),
    /// Deterministic string-keyed map of values.
    Map(BTreeMap<String, Value>),
    /// Immutable fixed-element `f32` embedding vector shared via `Arc`.
    Vector(Arc<[f32]>),
}

#[inline]
fn canonical_f64_bits(v: f64) -> u64 {
    if v.is_nan() {
        CANONICAL_F64_NAN_BITS
    } else if v == 0.0 {
        0.0f64.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
fn canonical_f32_bits(v: f32) -> u32 {
    if v.is_nan() {
        CANONICAL_F32_NAN_BITS
    } else if v == 0.0 {
        0.0f32.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
fn cmp_canonical_f64(a: f64, b: f64) -> Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            if a == 0.0 && b == 0.0 {
                Ordering::Equal
            } else {
                a.total_cmp(&b)
            }
        }
    }
}

#[inline]
fn cmp_canonical_f32(a: f32, b: f32) -> Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            if a == 0.0 && b == 0.0 {
                Ordering::Equal
            } else {
                a.total_cmp(&b)
            }
        }
    }
}

impl Value {
    /// Constructs a `Value::String` from any string-like value.
    #[must_use]
    pub fn string(s: impl Into<Arc<str>>) -> Self {
        Self::String(s.into())
    }

    /// Constructs a `Value::Bytes` from a byte slice or vector.
    #[must_use]
    pub fn bytes(b: impl Into<Arc<[u8]>>) -> Self {
        Self::Bytes(b.into())
    }

    /// Constructs a `Value::Vector` from an `f32` slice or vector.
    #[must_use]
    pub fn vector(v: impl Into<Arc<[f32]>>) -> Self {
        Self::Vector(v.into())
    }

    /// Returns a stable type-ordering rank used across heterogeneous comparisons.
    #[must_use]
    pub const fn type_rank(&self) -> u8 {
        match self {
            Self::Null => 0,
            Self::Bool(_) => 1,
            Self::Int(_) => 2,
            Self::Float(_) => 3,
            Self::String(_) => 4,
            Self::Bytes(_) => 5,
            Self::Date(_) => 6,
            Self::DateTime(_) => 7,
            Self::Duration(_) => 8,
            Self::List(_) => 9,
            Self::Map(_) => 10,
            Self::Vector(_) => 11,
        }
    }

    /// Returns a concise human-readable type name.
    #[must_use]
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Null => "NULL",
            Self::Bool(_) => "BOOLEAN",
            Self::Int(_) => "INTEGER",
            Self::Float(_) => "FLOAT",
            Self::String(_) => "STRING",
            Self::Bytes(_) => "BYTES",
            Self::Date(_) => "DATE",
            Self::DateTime(_) => "DATETIME",
            Self::Duration(_) => "DURATION",
            Self::List(_) => "LIST",
            Self::Map(_) => "MAP",
            Self::Vector(_) => "VECTOR",
        }
    }

    /// Returns `true` when this value is `Value::Null`.
    #[must_use]
    pub const fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Validates that a `VECTOR` value contains only finite numbers (no `NaN` or `±Inf`).
    pub fn validate_finite_vector(&self) -> Result<()> {
        if let Self::Vector(vec) = self
            && let Some((idx, bad)) = vec.iter().enumerate().find(|(_, x)| !x.is_finite())
        {
            return Err(ErgoError::InvalidValue(format!(
                "vector contains non-finite component {bad} at index {idx}"
            )));
        }
        Ok(())
    }

    /// Deterministic total ordering across all 12 value variants.
    #[must_use]
    pub fn total_cmp(&self, other: &Self) -> Ordering {
        let rank_cmp = self.type_rank().cmp(&other.type_rank());
        if rank_cmp != Ordering::Equal {
            return rank_cmp;
        }
        match (self, other) {
            (Self::Null, Self::Null) => Ordering::Equal,
            (Self::Bool(a), Self::Bool(b)) => a.cmp(b),
            (Self::Int(a), Self::Int(b)) => a.cmp(b),
            (Self::Float(a), Self::Float(b)) => cmp_canonical_f64(*a, *b),
            (Self::String(a), Self::String(b)) => a.as_ref().cmp(b.as_ref()),
            (Self::Bytes(a), Self::Bytes(b)) => a.as_ref().cmp(b.as_ref()),
            (Self::Date(a), Self::Date(b)) => a.cmp(b),
            (Self::DateTime(a), Self::DateTime(b)) => a.cmp(b),
            (Self::Duration(a), Self::Duration(b)) => a.cmp(b),
            (Self::List(a), Self::List(b)) => {
                for (x, y) in a.iter().zip(b.iter()) {
                    let ord = x.total_cmp(y);
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                a.len().cmp(&b.len())
            }
            (Self::Map(a), Self::Map(b)) => {
                for ((ka, va), (kb, vb)) in a.iter().zip(b.iter()) {
                    let kord = ka.cmp(kb);
                    if kord != Ordering::Equal {
                        return kord;
                    }
                    let vord = va.total_cmp(vb);
                    if vord != Ordering::Equal {
                        return vord;
                    }
                }
                a.len().cmp(&b.len())
            }
            (Self::Vector(a), Self::Vector(b)) => {
                for (x, y) in a.iter().zip(b.iter()) {
                    let ord = cmp_canonical_f32(*x, *y);
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                a.len().cmp(&b.len())
            }
            // Equal type ranks always match identical variants above.
            _ => Ordering::Equal,
        }
    }

    /// Encodes this value into ErgoDB's compact little-endian binary format.
    pub fn encode(&self, buf: &mut BytesMut) -> Result<()> {
        let start_len = buf.len();
        self.encode_inner(buf, 0)?;
        let written = buf.len().saturating_sub(start_len);
        if written > MAX_ENCODED_VALUE_BYTES {
            return Err(ErgoError::InvalidValue(format!(
                "encoded value size {written} exceeds maximum {MAX_ENCODED_VALUE_BYTES} bytes"
            )));
        }
        Ok(())
    }

    fn encode_inner(&self, buf: &mut BytesMut, depth: usize) -> Result<()> {
        if depth > MAX_VALUE_DEPTH {
            return Err(ErgoError::InvalidValue(format!(
                "value nesting depth exceeds maximum {MAX_VALUE_DEPTH}"
            )));
        }
        match self {
            Self::Null => buf.put_u8(TAG_NULL),
            Self::Bool(false) => buf.put_u8(TAG_BOOL_FALSE),
            Self::Bool(true) => buf.put_u8(TAG_BOOL_TRUE),
            Self::Int(v) => {
                buf.put_u8(TAG_INT);
                buf.put_i64_le(*v);
            }
            Self::Float(v) => {
                buf.put_u8(TAG_FLOAT);
                buf.put_u64_le(v.to_bits());
            }
            Self::String(s) => {
                let bytes = s.as_bytes();
                let len = u32::try_from(bytes.len()).map_err(|_| {
                    ErgoError::InvalidValue("string exceeds u32 byte length limit".into())
                })?;
                buf.put_u8(TAG_STRING);
                buf.put_u32_le(len);
                buf.put_slice(bytes);
            }
            Self::Bytes(b) => {
                let len = u32::try_from(b.len())
                    .map_err(|_| ErgoError::InvalidValue("bytes exceed u32 length limit".into()))?;
                buf.put_u8(TAG_BYTES);
                buf.put_u32_le(len);
                buf.put_slice(b);
            }
            Self::Date(d) => {
                use chrono::Datelike;
                buf.put_u8(TAG_DATE);
                buf.put_i32_le(d.num_days_from_ce());
            }
            Self::DateTime(dt) => {
                buf.put_u8(TAG_DATETIME);
                buf.put_i64_le(dt.timestamp());
                buf.put_u32_le(dt.timestamp_subsec_nanos());
            }
            Self::Duration(nanos) => {
                buf.put_u8(TAG_DURATION);
                buf.put_i64_le(*nanos);
            }
            Self::List(items) => {
                let len = u32::try_from(items.len())
                    .map_err(|_| ErgoError::InvalidValue("list exceeds u32 length limit".into()))?;
                buf.put_u8(TAG_LIST);
                buf.put_u32_le(len);
                for item in items {
                    item.encode_inner(buf, depth + 1)?;
                }
            }
            Self::Map(map) => {
                let len = u32::try_from(map.len())
                    .map_err(|_| ErgoError::InvalidValue("map exceeds u32 length limit".into()))?;
                buf.put_u8(TAG_MAP);
                buf.put_u32_le(len);
                for (k, v) in map {
                    let kbytes = k.as_bytes();
                    let klen = u32::try_from(kbytes.len()).map_err(|_| {
                        ErgoError::InvalidValue("map key exceeds u32 byte length limit".into())
                    })?;
                    buf.put_u32_le(klen);
                    buf.put_slice(kbytes);
                    v.encode_inner(buf, depth + 1)?;
                }
            }
            Self::Vector(vec) => {
                let len = u32::try_from(vec.len()).map_err(|_| {
                    ErgoError::InvalidValue("vector exceeds u32 dimension limit".into())
                })?;
                buf.put_u8(TAG_VECTOR);
                buf.put_u32_le(len);
                for x in vec.iter() {
                    buf.put_f32_le(*x);
                }
            }
        }
        Ok(())
    }

    /// Decodes a value from the front of `cursor`, advancing it past the encoded bytes.
    pub fn decode(cursor: &mut &[u8]) -> Result<Self> {
        if cursor.len() > MAX_ENCODED_VALUE_BYTES {
            return Err(ErgoError::Corruption(format!(
                "encoded value buffer size {} exceeds maximum {MAX_ENCODED_VALUE_BYTES} bytes",
                cursor.len()
            )));
        }
        Self::decode_inner(cursor, 0)
    }

    fn decode_inner(cursor: &mut &[u8], depth: usize) -> Result<Self> {
        if depth > MAX_VALUE_DEPTH {
            return Err(ErgoError::Corruption(format!(
                "decoded value nesting depth exceeds maximum {MAX_VALUE_DEPTH}"
            )));
        }
        let tag = take_u8(cursor, "value tag")?;
        match tag {
            TAG_NULL => Ok(Self::Null),
            TAG_BOOL_FALSE => Ok(Self::Bool(false)),
            TAG_BOOL_TRUE => Ok(Self::Bool(true)),
            TAG_INT => Ok(Self::Int(take_i64(cursor, "int")?)),
            TAG_FLOAT => {
                let bits = take_u64(cursor, "float")?;
                Ok(Self::Float(f64::from_bits(bits)))
            }
            TAG_STRING => {
                let len = take_len(cursor, 1, "string")?;
                let slice = take_slice(cursor, len, "string")?;
                let s = std::str::from_utf8(slice)
                    .map_err(|e| ErgoError::Corruption(format!("invalid UTF-8 in string: {e}")))?;
                Ok(Self::String(Arc::from(s)))
            }
            TAG_BYTES => {
                let len = take_len(cursor, 1, "bytes")?;
                let slice = take_slice(cursor, len, "bytes")?;
                Ok(Self::Bytes(Arc::from(slice)))
            }
            TAG_DATE => {
                let days = take_i32(cursor, "date days_from_ce")?;
                let date = NaiveDate::from_num_days_from_ce_opt(days).ok_or_else(|| {
                    ErgoError::Corruption(format!("invalid date days_from_ce: {days}"))
                })?;
                Ok(Self::Date(date))
            }
            TAG_DATETIME => {
                let secs = take_i64(cursor, "datetime secs")?;
                let nanos = take_u32(cursor, "datetime nanos")?;
                if nanos >= 1_000_000_000 {
                    return Err(ErgoError::Corruption(format!(
                        "invalid datetime subsecond nanos: {nanos}"
                    )));
                }
                let dt = Utc.timestamp_opt(secs, nanos).single().ok_or_else(|| {
                    ErgoError::Corruption(format!("invalid datetime ({secs}, {nanos})"))
                })?;
                Ok(Self::DateTime(dt))
            }
            TAG_DURATION => Ok(Self::Duration(take_i64(cursor, "duration nanos")?)),
            TAG_LIST => {
                let count = take_len(cursor, 1, "list length")?;
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(Self::decode_inner(cursor, depth + 1)?);
                }
                Ok(Self::List(items))
            }
            TAG_MAP => {
                let count = take_len(cursor, 5, "map length")?;
                let mut map = BTreeMap::new();
                for _ in 0..count {
                    let klen = take_len(cursor, 1, "map key length")?;
                    let kbytes = take_slice(cursor, klen, "map key")?;
                    let key = std::str::from_utf8(kbytes)
                        .map_err(|e| {
                            ErgoError::Corruption(format!("invalid UTF-8 in map key: {e}"))
                        })?
                        .to_owned();
                    let val = Self::decode_inner(cursor, depth + 1)?;
                    map.insert(key, val);
                }
                Ok(Self::Map(map))
            }
            TAG_VECTOR => {
                let count = take_len(cursor, 4, "vector length")?;
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    if cursor.remaining() < 4 {
                        return Err(ErgoError::Corruption(
                            "unexpected EOF decoding vector element".into(),
                        ));
                    }
                    out.push(cursor.get_f32_le());
                }
                Ok(Self::Vector(Arc::from(out)))
            }
            other => Err(ErgoError::Corruption(format!(
                "unknown value type tag: {other}"
            ))),
        }
    }

    /// Approximate heap footprint in bytes (used for memory budgeting).
    #[must_use]
    pub fn approx_size_bytes(&self) -> usize {
        match self {
            Self::Null | Self::Bool(_) => 1,
            Self::Int(_) | Self::Float(_) | Self::Duration(_) => 8,
            Self::Date(_) => 4,
            Self::DateTime(_) => 12,
            Self::String(s) => s.len(),
            Self::Bytes(b) => b.len(),
            Self::Vector(v) => v.len().saturating_mul(4),
            Self::List(items) => items
                .iter()
                .map(Self::approx_size_bytes)
                .fold(0usize, usize::saturating_add),
            Self::Map(map) => map
                .iter()
                .map(|(k, v)| k.len().saturating_add(v.approx_size_bytes()))
                .fold(0usize, usize::saturating_add),
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        self.total_cmp(other) == Ordering::Equal
    }
}

impl Eq for Value {}

impl PartialOrd for Value {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Value {
    fn cmp(&self, other: &Self) -> Ordering {
        self.total_cmp(other)
    }
}

impl Hash for Value {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.type_rank().hash(state);
        match self {
            Self::Null => {}
            Self::Bool(b) => b.hash(state),
            Self::Int(i) => i.hash(state),
            Self::Float(f) => canonical_f64_bits(*f).hash(state),
            Self::String(s) => s.as_ref().hash(state),
            Self::Bytes(b) => b.as_ref().hash(state),
            Self::Date(d) => d.hash(state),
            Self::DateTime(dt) => dt.hash(state),
            Self::Duration(d) => d.hash(state),
            Self::List(items) => items.hash(state),
            Self::Map(map) => map.hash(state),
            Self::Vector(vec) => {
                vec.len().hash(state);
                for x in vec.iter() {
                    canonical_f32_bits(*x).hash(state);
                }
            }
        }
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}

impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}

impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Self::Int(i64::from(v))
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Self::Float(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Self::String(Arc::from(v))
    }
}

impl From<String> for Value {
    fn from(v: String) -> Self {
        Self::String(Arc::from(v))
    }
}

impl From<Vec<u8>> for Value {
    fn from(v: Vec<u8>) -> Self {
        Self::Bytes(Arc::from(v))
    }
}

impl From<Vec<f32>> for Value {
    fn from(v: Vec<f32>) -> Self {
        Self::Vector(Arc::from(v))
    }
}

#[inline]
fn take_u8(cursor: &mut &[u8], ctx: &str) -> Result<u8> {
    if cursor.remaining() < 1 {
        return Err(ErgoError::Corruption(format!(
            "unexpected EOF decoding {ctx}"
        )));
    }
    Ok(cursor.get_u8())
}

#[inline]
fn take_i32(cursor: &mut &[u8], ctx: &str) -> Result<i32> {
    if cursor.remaining() < 4 {
        return Err(ErgoError::Corruption(format!(
            "unexpected EOF decoding {ctx}"
        )));
    }
    Ok(cursor.get_i32_le())
}

#[inline]
fn take_u32(cursor: &mut &[u8], ctx: &str) -> Result<u32> {
    if cursor.remaining() < 4 {
        return Err(ErgoError::Corruption(format!(
            "unexpected EOF decoding {ctx}"
        )));
    }
    Ok(cursor.get_u32_le())
}

#[inline]
fn take_i64(cursor: &mut &[u8], ctx: &str) -> Result<i64> {
    if cursor.remaining() < 8 {
        return Err(ErgoError::Corruption(format!(
            "unexpected EOF decoding {ctx}"
        )));
    }
    Ok(cursor.get_i64_le())
}

#[inline]
fn take_u64(cursor: &mut &[u8], ctx: &str) -> Result<u64> {
    if cursor.remaining() < 8 {
        return Err(ErgoError::Corruption(format!(
            "unexpected EOF decoding {ctx}"
        )));
    }
    Ok(cursor.get_u64_le())
}

#[inline]
fn take_len(cursor: &mut &[u8], elem_min_bytes: usize, ctx: &str) -> Result<usize> {
    let raw = take_u32(cursor, ctx)? as usize;
    let max_possible = cursor.remaining() / elem_min_bytes.max(1);
    if raw > max_possible {
        return Err(ErgoError::Corruption(format!(
            "{ctx} count {raw} exceeds remaining buffer capacity ({max_possible})"
        )));
    }
    Ok(raw)
}

#[inline]
fn take_slice<'a>(cursor: &mut &'a [u8], len: usize, ctx: &str) -> Result<&'a [u8]> {
    if cursor.remaining() < len {
        return Err(ErgoError::Corruption(format!(
            "unexpected EOF decoding {ctx} (need {len} bytes, have {})",
            cursor.remaining()
        )));
    }
    let (head, tail) = cursor.split_at(len);
    *cursor = tail;
    Ok(head)
}
