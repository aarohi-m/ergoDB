
//! Expression evaluation with three-valued `NULL` logic.
 
use std::cmp::Ordering;
use std::collections::BTreeMap;
 
use ergo_parser::{BinaryOp, UnaryOp};
use ergo_planner::BExpr;
use ergo_storage::StorageBackend;
use ergocore::{EdgeRecord, ErgoError, NodeRecord, Result, Value};
 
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
        BExpr::Prop { slot, key, .. } => Ok(match (row.get(*slot), key) {
            (Some(Bound::Node(n)), Some(k)) => n.properties.get(k).cloned().unwrap_or(Value::Null),
            (Some(Bound::Edge(e)), Some(k)) => e.properties.get(k).cloned().unwrap_or(Value::Null),
            _ => Value::Null,
        }),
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
        BExpr::Binary { op, left, right } => {
            let l = eval(left, row, ctx)?;
            let r = eval(right, row, ctx)?;
            eval_binary(*op, &l, &r)
        }
        BExpr::IsNull { operand, negated } => {
            let v = eval(operand, row, ctx)?;
            Ok(Value::Bool(matches!(v, Value::Null) != *negated))
        }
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
 
fn eval_binary(op: BinaryOp, l: &Value, r: &Value) -> Result<Value> {
    match op {
        BinaryOp::And => {
            let (a, b) = (tri(l)?, tri(r)?);
            Ok(tri_to_value(match (a, b) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            }))
        }
        BinaryOp::Or => {
            let (a, b) = (tri(l)?, tri(r)?);
            Ok(tri_to_value(match (a, b) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            }))
        }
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
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
            arithmetic(op, l, r)
        }
    }
}
 
/// Equality with `NULL` propagation. Values of incomparable types are unequal.
fn equal(l: &Value, r: &Value) -> Option<bool> {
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
 
/// Ordering with `NULL` and incomparable types yielding no answer.
fn ordering(l: &Value, r: &Value) -> Option<Ordering> {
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
 
/// Cross-type numeric comparison for `Int` and `Float`.
pub fn numeric_cmp(l: &Value, r: &Value) -> Option<Ordering> {
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
        (Value::Int(a), Value::Float(b)) => Some(f64_cmp(*a as f64, *b)),
        (Value::Float(a), Value::Int(b)) => Some(f64_cmp(*a, *b as f64)),
        (Value::Float(a), Value::Float(b)) => Some(f64_cmp(*a, *b)),
        _ => None,
    }
}
 
fn f64_cmp(a: f64, b: f64) -> Ordering {
    if a == b || (a.is_nan() && b.is_nan()) {
        Ordering::Equal
    } else {
        a.total_cmp(&b)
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
        type_name(v)
    ))
}
 
const fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NULL",
        Value::Bool(_) => "BOOLEAN",
        Value::Int(_) => "INTEGER",
        Value::Float(_) => "FLOAT",
        Value::String(_) => "STRING",
        Value::Bytes(_) => "BYTES",
        Value::Date(_) => "DATE",
        Value::DateTime(_) => "DATETIME",
        Value::Duration(_) => "DURATION",
        Value::List(_) => "LIST",
        Value::Map(_) => "MAP",
        Value::Vector(_) => "VECTOR",
    }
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
 
fn named_props(
    props: &BTreeMap<ergocore::PropKeyId, Value>,
    storage: &dyn StorageBackend,
) -> Value {
    let mut out = BTreeMap::new();
    for (k, v) in props {
        if let Some(name) = storage.prop_key_name(*k) {
            out.insert(name, v.clone());
        }
    }
    Value::Map(out)
}
 