//! Expression evaluation with three-valued `NULL` logic and exact cross-type numerics.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use ergo_core::{EdgeRecord, ErgoError, NodeRecord, PropKeyId, Result, Value};
use ergo_parser::{BinaryOp, UnaryOp};
use ergo_planner::BExpr;
use ergo_storage::StorageBackend;

use crate::{Bound, Row};

/// Read-only inputs needed to evaluate expressions.
pub struct EvalCtx<'a> {
    /// Storage used to resolve label and property names for entity values.
    pub storage: &'a dyn StorageBackend,
    /// Query parameters.
    pub params: &'a BTreeMap<String, Value>,
}

/// Evaluates `expr` against `row`.
///
/// # Errors
/// Returns [`ErgoError::InvalidInput`] for missing parameters, type errors, division by zero,
/// and integer overflow.
pub fn eval(expr: &BExpr, row: &Row, ctx: &EvalCtx<'_>) -> Result<Value> {
    match expr {
        BExpr::Const(v) => Ok(v.clone()),
        BExpr::Param(name) => ctx
            .params
            .get(name)
            .cloned()
            .ok_or_else(|| ErgoError::InvalidInput(format!("missing parameter ${name}"))),
        BExpr::Node(slot) => match row.get(*slot) {
            Some(Bound::Node(n)) => node_value(n, ctx.storage),
            _ => Ok(Value::Null),
        },
        BExpr::Edge(slot) => match row.get(*slot) {
            Some(Bound::Edge(e)) => edge_value(e, ctx.storage),
            _ => Ok(Value::Null),
        },
        BExpr::Prop { slot, key, name } => Ok(match row.get(*slot) {
            Some(Bound::Node(n)) => {
                if let Some(k) = key {
                    n.properties.get(k).cloned().unwrap_or(Value::Null)
                } else if let Some(k) = ctx.storage.prop_key_id(name) {
                    // Handles property keys interned by an earlier CREATE/SET in the same statement.
                    n.properties.get(&k).cloned().unwrap_or(Value::Null)
                } else {
                    Value::Null
                }
            }
            Some(Bound::Edge(e)) => {
                if let Some(k) = key {
                    e.properties.get(k).cloned().unwrap_or(Value::Null)
                } else if let Some(k) = ctx.storage.prop_key_id(name) {
                    e.properties.get(&k).cloned().unwrap_or(Value::Null)
                } else {
                    Value::Null
                }
            }
            _ => Value::Null,
        }),
        BExpr::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(eval(item, row, ctx)?);
            }
            Ok(Value::List(out))
        }
        BExpr::Map(entries) => {
            let mut out = BTreeMap::new();
            for (k, v) in entries {
                out.insert(k.clone(), eval(v, row, ctx)?);
            }
            Ok(Value::Map(out))
        }
        BExpr::Func { name, args } => eval_func(name, args, row, ctx),
        BExpr::Unary { op, operand } => {
            let v = eval(operand, row, ctx)?;
            match op {
                UnaryOp::Not => Ok(tri_to_value(tri(&v)?.map(|b| !b))),
                UnaryOp::Neg => match v {
                    Value::Null => Ok(Value::Null),
                    Value::Int(n) => n
                        .checked_neg()
                        .map(Value::Int)
                        .ok_or_else(|| ErgoError::InvalidInput("integer overflow".into())),
                    Value::Float(f) => Ok(Value::Float(-f)),
                    other => Err(type_error("unary '-'", &other)),
                },
            }
        }
        BExpr::Binary { op, left, right } => eval_binary_expr(*op, left, right, row, ctx),
        BExpr::IsNull { operand, negated } => {
            let v = eval(operand, row, ctx)?;
            Ok(Value::Bool(matches!(v, Value::Null) != *negated))
        }
    }
}

fn eval_func(name: &str, args: &[BExpr], row: &Row, ctx: &EvalCtx<'_>) -> Result<Value> {
    match name {
        "ID" => {
            expect_arity(name, args, 1)?;
            Ok(match &args[0] {
                BExpr::Node(slot) => match row.get(*slot) {
                    Some(Bound::Node(n)) => {
                        Value::Int(i64::try_from(n.id.get()).unwrap_or(i64::MAX))
                    }
                    _ => Value::Null,
                },
                BExpr::Edge(slot) => match row.get(*slot) {
                    Some(Bound::Edge(e)) => {
                        Value::Int(i64::try_from(e.id.get()).unwrap_or(i64::MAX))
                    }
                    _ => Value::Null,
                },
                other => match eval(other, row, ctx)? {
                    Value::Map(m) => m.get("id").cloned().unwrap_or(Value::Null),
                    Value::Null => Value::Null,
                    bad => return Err(type_error("ID()", &bad)),
                },
            })
        }
        "LABELS" => {
            expect_arity(name, args, 1)?;
            if let BExpr::Node(slot) = &args[0] {
                return Ok(match row.get(*slot) {
                    Some(Bound::Node(n)) => Value::List(
                        n.labels
                            .iter()
                            .map(|l| Value::string(ctx.storage.label_name(*l).unwrap_or_default()))
                            .collect(),
                    ),
                    _ => Value::Null,
                });
            }
            Err(ErgoError::InvalidInput(
                "LABELS() expects a node variable".into(),
            ))
        }
        "TYPE" => {
            expect_arity(name, args, 1)?;
            if let BExpr::Edge(slot) = &args[0] {
                return Ok(match row.get(*slot) {
                    Some(Bound::Edge(e)) => {
                        Value::string(ctx.storage.rel_type_name(e.rel_type).unwrap_or_default())
                    }
                    _ => Value::Null,
                });
            }
            Err(ErgoError::InvalidInput(
                "TYPE() expects a relationship variable".into(),
            ))
        }
        "KEYS" => {
            expect_arity(name, args, 1)?;
            match eval(&args[0], row, ctx)? {
                Value::Null => Ok(Value::Null),
                Value::Map(m) => {
                    if let Some(Value::Map(props)) = m.get("properties")
                        && m.contains_key("id")
                    {
                        Ok(Value::List(
                            props.keys().map(|k| Value::string(k.clone())).collect(),
                        ))
                    } else {
                        Ok(Value::List(
                            m.keys().map(|k| Value::string(k.clone())).collect(),
                        ))
                    }
                }
                bad => Err(type_error("KEYS()", &bad)),
            }
        }
        "SIZE" => {
            expect_arity(name, args, 1)?;
            match eval(&args[0], row, ctx)? {
                Value::Null => Ok(Value::Null),
                Value::String(s) => Ok(Value::Int(
                    i64::try_from(s.chars().count()).unwrap_or(i64::MAX),
                )),
                Value::List(xs) => Ok(Value::Int(i64::try_from(xs.len()).unwrap_or(i64::MAX))),
                Value::Vector(v) => Ok(Value::Int(i64::try_from(v.len()).unwrap_or(i64::MAX))),
                bad => Err(type_error("SIZE()", &bad)),
            }
        }
        "LOWER" => {
            expect_arity(name, args, 1)?;
            match eval(&args[0], row, ctx)? {
                Value::Null => Ok(Value::Null),
                Value::String(s) => Ok(Value::string(s.to_lowercase())),
                bad => Err(type_error("LOWER()", &bad)),
            }
        }
        "UPPER" => {
            expect_arity(name, args, 1)?;
            match eval(&args[0], row, ctx)? {
                Value::Null => Ok(Value::Null),
                Value::String(s) => Ok(Value::string(s.to_uppercase())),
                bad => Err(type_error("UPPER()", &bad)),
            }
        }
        "COALESCE" => {
            for arg in args {
                let v = eval(arg, row, ctx)?;
                if !matches!(v, Value::Null) {
                    return Ok(v);
                }
            }
            Ok(Value::Null)
        }
        _ => Err(ErgoError::InvalidInput(format!(
            "unknown function '{name}'"
        ))),
    }
}

fn expect_arity(name: &str, args: &[BExpr], expected: usize) -> Result<()> {
    if args.len() == expected {
        Ok(())
    } else {
        Err(ErgoError::InvalidInput(format!(
            "function '{name}' expects {expected} argument(s), got {}",
            args.len()
        )))
    }
}

/// Interprets a predicate result as a three-valued truth value.
///
/// # Errors
/// Returns [`ErgoError::InvalidInput`] when the value is not boolean or `NULL`.
pub fn tri(v: &Value) -> Result<Option<bool>> {
    match v {
        Value::Bool(b) => Ok(Some(*b)),
        Value::Null => Ok(None),
        other => Err(type_error("boolean context", other)),
    }
}

const fn tri_to_value(t: Option<bool>) -> Value {
    match t {
        Some(b) => Value::Bool(b),
        None => Value::Null,
    }
}

fn eval_binary_expr(
    op: BinaryOp,
    left: &BExpr,
    right: &BExpr,
    row: &Row,
    ctx: &EvalCtx<'_>,
) -> Result<Value> {
    // Short-circuit AND/OR so e.g. `FALSE AND (1 / 0 > 0)` returns FALSE cleanly.
    match op {
        BinaryOp::And => {
            let a = tri(&eval(left, row, ctx)?)?;
            if a == Some(false) {
                return Ok(Value::Bool(false));
            }
            let b = tri(&eval(right, row, ctx)?)?;
            return Ok(tri_to_value(match (a, b) {
                (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            }));
        }
        BinaryOp::Or => {
            let a = tri(&eval(left, row, ctx)?)?;
            if a == Some(true) {
                return Ok(Value::Bool(true));
            }
            let b = tri(&eval(right, row, ctx)?)?;
            return Ok(tri_to_value(match (a, b) {
                (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            }));
        }
        _ => {}
    }

    let l = eval(left, row, ctx)?;
    let r = eval(right, row, ctx)?;
    eval_binary(op, &l, &r)
}

fn eval_binary(op: BinaryOp, l: &Value, r: &Value) -> Result<Value> {
    match op {
        BinaryOp::Xor => {
            let (a, b) = (tri(l)?, tri(r)?);
            Ok(tri_to_value(match (a, b) {
                (Some(x), Some(y)) => Some(x != y),
                _ => None,
            }))
        }
        BinaryOp::Eq => Ok(tri_to_value(equal(l, r))),
        BinaryOp::NotEq => Ok(tri_to_value(equal(l, r).map(|b| !b))),
        BinaryOp::Lt => Ok(tri_to_value(ordering(l, r).map(|o| o == Ordering::Less))),
        BinaryOp::Le => Ok(tri_to_value(ordering(l, r).map(|o| o != Ordering::Greater))),
        BinaryOp::Gt => Ok(tri_to_value(ordering(l, r).map(|o| o == Ordering::Greater))),
        BinaryOp::Ge => Ok(tri_to_value(ordering(l, r).map(|o| o != Ordering::Less))),
        BinaryOp::In => eval_in(l, r),
        BinaryOp::StartsWith => eval_str_pred(l, r, "STARTS WITH", |a, b| a.starts_with(b)),
        BinaryOp::EndsWith => eval_str_pred(l, r, "ENDS WITH", |a, b| a.ends_with(b)),
        BinaryOp::Contains => eval_str_pred(l, r, "CONTAINS", |a, b| a.contains(b)),
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
            arithmetic(op, l, r)
        }
        BinaryOp::And | BinaryOp::Or => {
            Err(ErgoError::InvalidInput("unexpected logical op".into()))
        }
    }
}

fn eval_in(item: &Value, container: &Value) -> Result<Value> {
    match container {
        Value::Null => Ok(Value::Null),
        Value::List(xs) => {
            let mut saw_null = false;
            for x in xs {
                match equal(item, x) {
                    Some(true) => return Ok(Value::Bool(true)),
                    None => saw_null = true,
                    Some(false) => {}
                }
            }
            if saw_null {
                Ok(Value::Null)
            } else {
                Ok(Value::Bool(false))
            }
        }
        other => Err(type_error("IN right-hand side", other)),
    }
}

fn eval_str_pred(
    l: &Value,
    r: &Value,
    op: &str,
    pred: impl Fn(&str, &str) -> bool,
) -> Result<Value> {
    if matches!(l, Value::Null) || matches!(r, Value::Null) {
        return Ok(Value::Null);
    }
    match (l, r) {
        (Value::String(a), Value::String(b)) => Ok(Value::Bool(pred(a.as_ref(), b.as_ref()))),
        (Value::String(_), other) => Err(type_error(op, other)),
        (other, _) => Err(type_error(op, other)),
    }
}

/// Equality with `NULL` propagation. Cross-type numeric values compare numerically.
pub fn equal(l: &Value, r: &Value) -> Option<bool> {
    if matches!(l, Value::Null) || matches!(r, Value::Null) {
        return None;
    }
    if let Some(o) = numeric_cmp(l, r) {
        return Some(o == Ordering::Equal);
    }
    if std::mem::discriminant(l) == std::mem::discriminant(r) {
        return Some(l.total_cmp(r) == Ordering::Equal);
    }
    Some(false)
}

/// Ordering with `NULL` and incomparable types yielding `None`.
pub fn ordering(l: &Value, r: &Value) -> Option<Ordering> {
    if matches!(l, Value::Null) || matches!(r, Value::Null) {
        return None;
    }
    if let Some(o) = numeric_cmp(l, r) {
        return Some(o);
    }
    if std::mem::discriminant(l) == std::mem::discriminant(r) {
        return Some(l.total_cmp(r));
    }
    None
}

/// Exact cross-type numeric comparison for `Int` and `Float` with no precision loss above `2^53`.
#[must_use]
pub fn numeric_cmp(l: &Value, r: &Value) -> Option<Ordering> {
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
        (Value::Int(a), Value::Float(b)) => Some(cmp_i64_f64(*a, *b)),
        (Value::Float(a), Value::Int(b)) => Some(cmp_i64_f64(*b, *a).reverse()),
        (Value::Float(a), Value::Float(b)) => Some(f64_cmp(*a, *b)),
        _ => None,
    }
}

fn cmp_i64_f64(i: i64, f: f64) -> Ordering {
    if f.is_nan() {
        return Ordering::Less;
    }
    if f >= 9_223_372_036_854_775_808.0 {
        return Ordering::Less;
    }
    if f < -9_223_372_036_854_775_808.0 {
        return Ordering::Greater;
    }
    let trunc = f.trunc();
    let fi = trunc as i64;
    match i.cmp(&fi) {
        Ordering::Equal => {
            if f > trunc {
                Ordering::Less
            } else if f < trunc {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        }
        other => other,
    }
}

fn f64_cmp(a: f64, b: f64) -> Ordering {
    if a.is_nan() && b.is_nan() {
        Ordering::Equal
    } else if a.is_nan() {
        Ordering::Greater
    } else if b.is_nan() {
        Ordering::Less
    } else if a == 0.0 && b == 0.0 {
        Ordering::Equal
    } else {
        a.total_cmp(&b)
    }
}

/// Canonical deduplication key aligning `Int(7)` and `Float(7.0)` for `DISTINCT` / `GROUP BY`.
#[must_use]
pub fn canonical_distinct_key(v: &Value) -> Value {
    const EXACT: f64 = 9_007_199_254_740_992.0; // 2^53
    match v {
        Value::Float(f) if f.is_finite() && f.fract() == 0.0 && f.abs() < EXACT => {
            Value::Int(*f as i64)
        }
        Value::List(xs) => Value::List(xs.iter().map(canonical_distinct_key).collect()),
        Value::Map(m) => Value::Map(
            m.iter()
                .map(|(k, val)| (k.clone(), canonical_distinct_key(val)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn arithmetic(op: BinaryOp, l: &Value, r: &Value) -> Result<Value> {
    if matches!(l, Value::Null) || matches!(r, Value::Null) {
        return Ok(Value::Null);
    }
    if let (BinaryOp::Add, Value::String(a), Value::String(b)) = (op, l, r) {
        let mut s = String::with_capacity(a.len() + b.len());
        s.push_str(a);
        s.push_str(b);
        return Ok(Value::string(s));
    }
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => int_arith(op, *a, *b),
        (Value::Int(a), Value::Float(b)) => float_arith(op, *a as f64, *b),
        (Value::Float(a), Value::Int(b)) => float_arith(op, *a, *b as f64),
        (Value::Float(a), Value::Float(b)) => float_arith(op, *a, *b),
        (a, _) => Err(type_error(op_name(op), a)),
    }
}

fn int_arith(op: BinaryOp, a: i64, b: i64) -> Result<Value> {
    let overflow = || ErgoError::InvalidInput("integer overflow".into());
    let zero = || ErgoError::InvalidInput("division by zero".into());
    let v = match op {
        BinaryOp::Add => a.checked_add(b).ok_or_else(overflow)?,
        BinaryOp::Sub => a.checked_sub(b).ok_or_else(overflow)?,
        BinaryOp::Mul => a.checked_mul(b).ok_or_else(overflow)?,
        BinaryOp::Div => a.checked_div(b).ok_or_else(zero)?,
        BinaryOp::Mod => a.checked_rem(b).ok_or_else(zero)?,
        _ => return Err(ErgoError::InvalidInput("not an arithmetic operator".into())),
    };
    Ok(Value::Int(v))
}

fn float_arith(op: BinaryOp, a: f64, b: f64) -> Result<Value> {
    let v = match op {
        BinaryOp::Add => a + b,
        BinaryOp::Sub => a - b,
        BinaryOp::Mul => a * b,
        BinaryOp::Div => a / b,
        BinaryOp::Mod => a % b,
        _ => return Err(ErgoError::InvalidInput("not an arithmetic operator".into())),
    };
    Ok(Value::Float(v))
}

const fn op_name(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "'+'",
        BinaryOp::Sub => "'-'",
        BinaryOp::Mul => "'*'",
        BinaryOp::Div => "'/'",
        BinaryOp::Mod => "'%'",
        _ => "operator",
    }
}

fn type_error(context: &str, v: &Value) -> ErgoError {
    ErgoError::InvalidInput(format!(
        "type error in {context}: unexpected {}",
        v.type_name()
    ))
}

/// Materializes a node as a map value: `id`, `labels`, and `properties`.
///
/// # Errors
/// Propagates storage errors while resolving label and property names.
pub fn node_value(n: &NodeRecord, storage: &dyn StorageBackend) -> Result<Value> {
    let labels = n
        .labels
        .iter()
        .map(|l| Value::string(storage.label_name(*l).unwrap_or_default()))
        .collect();
    let props = named_props(&n.properties, storage);
    Ok(entity_map(n.id.get(), "labels", Value::List(labels), props))
}

/// Materializes a relationship as a map value: `id`, `type`, and `properties`.
///
/// # Errors
/// Propagates storage errors while resolving names.
pub fn edge_value(e: &EdgeRecord, storage: &dyn StorageBackend) -> Result<Value> {
    let ty = Value::string(storage.rel_type_name(e.rel_type).unwrap_or_default());
    let props = named_props(&e.properties, storage);
    Ok(entity_map(e.id.get(), "type", ty, props))
}

fn entity_map(id: u64, kind_key: &str, kind: Value, props: Value) -> Value {
    let mut m = BTreeMap::new();
    m.insert(
        "id".to_owned(),
        Value::Int(i64::try_from(id).unwrap_or(i64::MAX)),
    );
    m.insert(kind_key.to_owned(), kind);
    m.insert("properties".to_owned(), props);
    Value::Map(m)
}

fn named_props(props: &BTreeMap<PropKeyId, Value>, storage: &dyn StorageBackend) -> Value {
    let mut out = BTreeMap::new();
    for (k, v) in props {
        if let Some(name) = storage.prop_key_name(*k) {
            out.insert(name, v.clone());
        }
    }
    Value::Map(out)
}
