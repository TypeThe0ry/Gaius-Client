//! Typed accessors over the raw GFIR value trees (`Value`), strict about numeric widths like the vanilla codecs.

use super::{ExecError, Res};
use crate::features::value::Value;

/// A map node with `get`-style accessors; every failure names the missing or mistyped field.
#[derive(Clone, Copy)]
pub struct Cfg<'a> {
    fields: &'a [(String, Value)],
    what: &'a str,
}

pub fn cfg<'a>(value: &'a Value, what: &'a str) -> Res<Cfg<'a>> {
    match value {
        Value::Map(fields) => Ok(Cfg { fields, what }),
        _ => Err(ExecError::Config(format!("{what}: expected a map"))),
    }
}

impl<'a> Cfg<'a> {
    pub fn what(&self) -> &'a str {
        self.what
    }

    pub fn get(&self, key: &str) -> Option<&'a Value> {
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn req(&self, key: &str) -> Res<&'a Value> {
        self.get(key)
            .ok_or_else(|| ExecError::Config(format!("{}: missing field {key}", self.what)))
    }

    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    fn bad(&self, key: &str, want: &str) -> ExecError {
        ExecError::Config(format!("{}.{key}: expected {want}", self.what))
    }

    pub fn i32(&self, key: &str) -> Res<i32> {
        match self.req(key)? {
            Value::I32(n) => Ok(*n),
            _ => Err(self.bad(key, "i32")),
        }
    }

    pub fn i32_or(&self, key: &str, default: i32) -> Res<i32> {
        match self.get(key) {
            None => Ok(default),
            Some(Value::I32(n)) => Ok(*n),
            Some(_) => Err(self.bad(key, "i32")),
        }
    }

    pub fn f32(&self, key: &str) -> Res<f32> {
        match self.req(key)? {
            Value::F32(n) => Ok(*n),
            _ => Err(self.bad(key, "f32")),
        }
    }

    pub fn f64(&self, key: &str) -> Res<f64> {
        match self.req(key)? {
            Value::F64(n) => Ok(*n),
            _ => Err(self.bad(key, "f64")),
        }
    }

    pub fn f64_or(&self, key: &str, default: f64) -> Res<f64> {
        match self.get(key) {
            None => Ok(default),
            Some(Value::F64(n)) => Ok(*n),
            Some(_) => Err(self.bad(key, "f64")),
        }
    }

    pub fn bool_or(&self, key: &str, default: bool) -> Res<bool> {
        match self.get(key) {
            None => Ok(default),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(self.bad(key, "bool")),
        }
    }

    pub fn str(&self, key: &str) -> Res<&'a str> {
        match self.req(key)? {
            Value::Str(s) => Ok(s),
            _ => Err(self.bad(key, "string")),
        }
    }

    /// An optional `[x, y, z]` offset (`Vec3i.offsetCodec(16)`: each component in -16..=16); default is zero.
    pub fn offset(&self) -> Res<[i32; 3]> {
        match self.get("offset") {
            None => Ok([0; 3]),
            Some(Value::List(items)) if items.len() == 3 => {
                let mut out = [0; 3];
                for (slot, item) in out.iter_mut().zip(items) {
                    match item {
                        Value::I32(n) if (-16..=16).contains(n) => *slot = *n,
                        _ => return Err(self.bad("offset", "components in -16..=16")),
                    }
                }
                Ok(out)
            }
            Some(_) => Err(self.bad("offset", "a list of three ints")),
        }
    }
}

/// The `type` discriminator of a codec dispatch node, with the `minecraft:` namespace stripped.
pub fn type_name<'a>(c: &Cfg<'a>) -> Res<&'a str> {
    let name = c.str("type")?;
    Ok(name.strip_prefix("minecraft:").unwrap_or(name))
}
