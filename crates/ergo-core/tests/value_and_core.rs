#![allow(missing_docs, clippy::unwrap_used, clippy::expect_used)]

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use bytes::BytesMut;
use chrono::{NaiveDate, TimeZone, Utc};
use ergo_core::{DbConfig, ErrorCode, MAX_VALUE_DEPTH, SourceSpan, Value};
use proptest::prelude::*;

fn hash_of(v: &Value) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

fn roundtrip(v: &Value) -> Value {
    let mut buf = BytesMut::new();
    v.encode(&mut buf).expect("encode should succeed");
    let mut slice: &[u8] = &buf;
    let decoded = Value::decode(&mut slice).expect("decode should succeed");
    assert!(slice.is_empty(), "trailing bytes after decode");
    decoded
}

#[test]
fn all_twelve_value_variants_roundtrip_binary_and_json() {
    let mut map = BTreeMap::new();
    map.insert("nested".into(), Value::Int(42));
    map.insert("empty".into(), Value::string(""));

    let values = vec![
        Value::Null,
        Value::Bool(false),
        Value::Bool(true),
        Value::Int(i64::MIN),
        Value::Int(0),
        Value::Int(i64::MAX),
        Value::Float(-123.456),
        Value::Float(0.0),
        Value::Float(-0.0),
        Value::Float(f64::NEG_INFINITY),
        Value::Float(f64::INFINITY),
        Value::Float(f64::NAN),
        Value::string("hello ErgoDB 🚀 日本語"),
        Value::bytes(vec![0u8, 1, 127, 128, 255]),
        Value::Date(NaiveDate::from_ymd_opt(2024, 2, 29).unwrap()),
        Value::Date(NaiveDate::from_ymd_opt(1960, 1, 1).unwrap()),
        Value::DateTime(Utc.with_ymd_and_hms(2026, 12, 22, 11, 30, 45).unwrap()),
        Value::Duration(-86_400_000_000_000),
        Value::List(vec![Value::Null, Value::Int(7), Value::string("x")]),
        Value::Map(map),
        Value::vector(vec![0.0f32, -0.0, 1.5, -2.25]),
    ];

    for v in &values {
        let dec = roundtrip(v);
        assert_eq!(&dec, v, "binary round-trip mismatch for {v:?}");
        assert_eq!(hash_of(&dec), hash_of(v));
        if !matches!(v, Value::Float(f) if !f.is_finite()) {
            let json = serde_json::to_string(v).expect("json serialize");
            let from_json: Value = serde_json::from_str(&json).expect("json deserialize");
            assert_eq!(&from_json, v, "json round-trip mismatch for {v:?}");
        }
    }
}

#[test]
fn float_and_vector_canonical_ordering_and_hashing() {
    let neg_zero = Value::Float(-0.0);
    let pos_zero = Value::Float(0.0);
    assert_eq!(neg_zero, pos_zero);
    assert_eq!(neg_zero.total_cmp(&pos_zero), Ordering::Equal);
    assert_eq!(hash_of(&neg_zero), hash_of(&pos_zero));

    let qnan1 = Value::Float(f64::from_bits(0x7ff8_0000_0000_0001));
    let qnan2 = Value::Float(f64::from_bits(0x7ff8_0000_0000_0099));
    assert_eq!(qnan1, qnan2);
    assert_eq!(hash_of(&qnan1), hash_of(&qnan2));

    let mut ordered = vec![
        Value::Float(f64::NAN),
        Value::Float(f64::INFINITY),
        Value::Float(1.0),
        Value::Float(0.0),
        Value::Float(-0.0),
        Value::Float(-1.0),
        Value::Float(f64::NEG_INFINITY),
        Value::Int(0),
        Value::Bool(true),
        Value::Null,
    ];
    ordered.sort();
    assert_eq!(ordered[0], Value::Null);
    assert_eq!(ordered[1], Value::Bool(true));
    assert_eq!(ordered[2], Value::Int(0));
    assert_eq!(ordered[3], Value::Float(f64::NEG_INFINITY));
    assert_eq!(ordered[8], Value::Float(f64::INFINITY));
    assert_eq!(ordered[9], Value::Float(f64::NAN));

    let mut set = HashSet::new();
    set.insert(neg_zero);
    assert!(set.contains(&pos_zero));
    set.insert(qnan1);
    assert!(set.contains(&qnan2));

    let v1 = Value::vector(vec![-0.0f32, f32::NAN]);
    let v2 = Value::vector(vec![0.0f32, f32::from_bits(0x7fc0_0005)]);
    assert_eq!(v1, v2);
    assert_eq!(hash_of(&v1), hash_of(&v2));
    assert!(v1.validate_finite_vector().is_err());
    assert!(
        Value::vector(vec![1.0f32, -2.0, 0.0])
            .validate_finite_vector()
            .is_ok()
    );

    let mut bmap = HashMap::new();
    bmap.insert(v1, "ok");
    assert_eq!(bmap.get(&v2), Some(&"ok"));
}

#[test]
fn decoder_rejects_corrupt_and_hostile_inputs() {
    // Empty buffer
    let mut empty: &[u8] = &[];
    assert_eq!(
        Value::decode(&mut empty).unwrap_err().code(),
        ErrorCode::Corruption
    );

    // Unknown tag
    let mut bad_tag: &[u8] = &[250u8];
    assert_eq!(
        Value::decode(&mut bad_tag).unwrap_err().code(),
        ErrorCode::Corruption
    );

    // Huge string length with tiny remaining buffer (OOM guard)
    let mut forged = vec![5u8]; // TAG_STRING
    forged.extend_from_slice(&u32::MAX.to_le_bytes());
    let mut forged_s: &[u8] = &forged;
    assert_eq!(
        Value::decode(&mut forged_s).unwrap_err().code(),
        ErrorCode::Corruption
    );

    // Invalid UTF-8 string
    let mut bad_utf8 = vec![5u8];
    bad_utf8.extend_from_slice(&2u32.to_le_bytes());
    bad_utf8.extend_from_slice(&[0xFF, 0xFE]);
    let mut bad_utf8_s: &[u8] = &bad_utf8;
    assert_eq!(
        Value::decode(&mut bad_utf8_s).unwrap_err().code(),
        ErrorCode::Corruption
    );

    // Invalid DateTime nanos (>= 1_000_000_000)
    let mut bad_dt = vec![8u8];
    bad_dt.extend_from_slice(&0i64.to_le_bytes());
    bad_dt.extend_from_slice(&1_500_000_000u32.to_le_bytes());
    let mut bad_dt_s: &[u8] = &bad_dt;
    assert_eq!(
        Value::decode(&mut bad_dt_s).unwrap_err().code(),
        ErrorCode::Corruption
    );

    // Excessive nesting depth
    let mut deep = Value::Int(1);
    for _ in 0..=MAX_VALUE_DEPTH + 2 {
        deep = Value::List(vec![deep]);
    }
    let mut buf = BytesMut::new();
    assert_eq!(
        deep.encode(&mut buf).unwrap_err().code(),
        ErrorCode::InvalidValue
    );

    let mut raw_deep = vec![10u8; 0];
    for _ in 0..=MAX_VALUE_DEPTH + 2 {
        raw_deep.push(10u8); // TAG_LIST
        raw_deep.extend_from_slice(&1u32.to_le_bytes());
    }
    raw_deep.push(0u8); // TAG_NULL
    let mut raw_deep_s: &[u8] = &raw_deep;
    assert_eq!(
        Value::decode(&mut raw_deep_s).unwrap_err().code(),
        ErrorCode::Corruption
    );
}

#[test]
fn config_validation_and_span_snippet() {
    let valid = DbConfig::default();
    assert!(valid.validate().is_ok());

    let bad = DbConfig {
        page_size: 5000,
        ..DbConfig::default()
    };
    assert_eq!(bad.validate().unwrap_err().code(), ErrorCode::InvalidConfig);

    let bad = DbConfig {
        buffer_pool_pages: 4,
        ..DbConfig::default()
    };
    assert_eq!(bad.validate().unwrap_err().code(), ErrorCode::InvalidConfig);

    let bad = DbConfig {
        max_path_hops: 0,
        ..DbConfig::default()
    };
    assert_eq!(bad.validate().unwrap_err().code(), ErrorCode::InvalidConfig);

    let query = "MATCH (p:Person)\nWHERE p.age >> 20\nRETURN p;";
    let start = query.find(">>").unwrap();
    let span = SourceSpan::new(start, start + 2, 2, 13);
    let snippet = span.render_snippet(query);
    assert!(snippet.contains("WHERE p.age >> 20"));
    assert!(snippet.contains("^^"));
}

fn arb_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        any::<f64>().prop_map(Value::Float),
        ".*".prop_map(Value::string),
        prop::collection::vec(any::<u8>(), 0..64).prop_map(Value::bytes),
        (-10_000i32..10_000i32).prop_map(|d| {
            Value::Date(NaiveDate::from_num_days_from_ce_opt(730_000 + d).unwrap())
        }),
        (-1_000_000_000i64..2_000_000_000i64, 0u32..999_999_999u32)
            .prop_map(|(s, n)| { Value::DateTime(Utc.timestamp_opt(s, n).single().unwrap()) }),
        any::<i64>().prop_map(Value::Duration),
        prop::collection::vec(any::<f32>(), 0..16).prop_map(Value::vector),
    ];
    leaf.prop_recursive(4, 32, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::List),
            prop::collection::btree_map("[a-z]{1,6}", inner, 0..5).prop_map(Value::Map),
        ]
    })
}

proptest! {
    #[test]
    fn value_roundtrip_and_order_laws(a in arb_value(), b in arb_value(), c in arb_value()) {
        let ra = roundtrip(&a);
        prop_assert_eq!(&ra, &a);
        prop_assert_eq!(hash_of(&ra), hash_of(&a));

        prop_assert_eq!(a.total_cmp(&a), Ordering::Equal);
        prop_assert_eq!(a.total_cmp(&b), b.total_cmp(&a).reverse());
        if a.total_cmp(&b) == Ordering::Less && b.total_cmp(&c) == Ordering::Less {
            prop_assert_eq!(a.total_cmp(&c), Ordering::Less);
        }
        if a == b {
            prop_assert_eq!(hash_of(&a), hash_of(&b));
        }
    }
}
