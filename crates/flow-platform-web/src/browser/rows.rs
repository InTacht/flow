//! Keyed row matching stays in Rust; the browser supplies row closures.
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

use flow_kernel::{element::PropError, js::host::HostInput};

use super::values::{Value, invoke};
#[derive(Clone, Hash, PartialEq, Eq)]
enum Key {
    Object(u32),
    String(String),
    BigInt(String),
    Symbol(u32),
    Number(u64),
    Primitive(u32),
}
impl Key {
    fn of(value: &Value) -> Result<Self, PropError> {
        Ok(match value.kind() {
            3 => {
                let number = value.as_number().unwrap_or(f64::NAN);
                // Match the native rows' SameValueZero semantics.
                Self::Number(
                    if number == 0.0 {
                        0.0
                    } else if number.is_nan() {
                        f64::NAN
                    } else {
                        number
                    }
                    .to_bits(),
                )
            }
            4 => Self::String(value.as_string().unwrap_or_default()),
            5..=7 => Self::Object(invoke(33, value.0, 0, 0, 0.0) as u32),
            0..=2 => Self::Primitive(value.0),
            8 => Self::Symbol(invoke(33, value.0, 0, 0, 0.0) as u32),
            9 => Self::BigInt(
                Value::checked(invoke(43, value.0, 0, 0, 0.0))?
                    .as_string()
                    .unwrap_or_default(),
            ),
            _ => return Err(PropError("unknown row key kind".into())),
        })
    }
}
struct Row {
    key: Key,
    _key_value: Value,
    value: Value,
}
#[derive(Default)]
pub(super) struct Rows {
    lists: RefCell<Vec<Option<Vec<Row>>>>,
    disposed: RefCell<HashSet<usize>>,
}
impl Rows {
    fn dispose(row: Row) {
        if let Ok(dispose) = row.value.get("dispose") {
            let _ = Value::array([]).and_then(|args| dispose.call(&Value(0), &args));
        }
    }
    pub(super) fn call(&self, op: u32, args: &Value) -> Result<Value, PropError> {
        if op == 310 {
            let mut lists = self.lists.borrow_mut();
            let id = lists.len();
            lists.push(Some(Vec::new()));
            return Ok(Value::number(id as f64));
        }
        let id = args
            .index(0)?
            .as_number()
            .ok_or_else(|| PropError("invalid row list".into()))? as usize;
        if op == 312 {
            self.disposed.borrow_mut().insert(id);
            let old = self
                .lists
                .borrow_mut()
                .get_mut(id)
                .and_then(Option::take)
                .unwrap_or_default();
            for row in old {
                Self::dispose(row);
            }
            return Ok(Value(0));
        }
        if self.disposed.borrow().contains(&id) {
            return Err(PropError("row list disposed".into()));
        }
        let old = self
            .lists
            .borrow_mut()
            .get_mut(id)
            .and_then(Option::take)
            .ok_or_else(|| PropError("row list disposed or updating".into()))?;
        let mut old: Vec<_> = old.into_iter().map(Some).collect();
        let mut keys: HashMap<Key, Vec<usize>> = HashMap::new();
        // Key values remain retained, so object identities cannot disappear.
        for (index, row) in old.iter().enumerate().rev() {
            let row = row.as_ref().unwrap();
            keys.entry(row.key.clone()).or_default().push(index);
        }
        let mut next = Vec::new();
        let result = (|| {
            let items = args.index(1)?;
            let factory = args.index(2)?;
            let key_fn = args.index(3)?;
            let source = is_source(&items);
            let length = if source {
                source_count(&items)?
            } else {
                items.length()?.unwrap_or(0)
            };
            if source
                && source_changes(&items)?.is_empty()
                && old.iter().flatten().count() == length
            {
                for row in old.iter_mut() {
                    if let Some(row) = row.take() {
                        next.push(row);
                    }
                }
                return Value::array(
                    next.iter()
                        .map(|row| row.value.get("output"))
                        .collect::<Result<Vec<_>, _>>()?,
                );
            }
            if length > 1_000_000 {
                return Err(PropError("row count exceeds traversal limit".into()));
            }
            for index in 0..length {
                let item = if source {
                    source_get(&items, index)?
                } else {
                    items.index(index)?
                };
                let position = Value::number(index as f64);
                let key_value = if key_fn.kind() == 6 {
                    key_fn.call(&Value(0), &Value::array([item.clone(), position.clone()])?)?
                } else if key_fn.as_string().as_deref() == Some("index") {
                    position.clone()
                } else {
                    item.clone()
                };
                let key = Key::of(&key_value)?;
                if let Some(row) = keys
                    .get_mut(&key)
                    .and_then(Vec::pop)
                    .and_then(|index| old[index].take())
                {
                    let result = (|| {
                        for (name, value) in [("item", item), ("index", position)] {
                            let signal = row.value.get(name)?;
                            signal
                                .get("set")?
                                .call(&Value(0), &Value::array([value])?)?;
                        }
                        Ok::<_, PropError>(())
                    })();
                    next.push(row);
                    result?;
                } else {
                    let value = factory.call(&Value(0), &Value::array([item, position])?)?;
                    next.push(Row {
                        key,
                        _key_value: key_value,
                        value,
                    });
                }
            }
            Value::array(
                next.iter()
                    .map(|row| row.value.get("output"))
                    .collect::<Result<Vec<_>, _>>()?,
            )
        })();
        for row in old.into_iter().flatten() {
            Self::dispose(row);
        }
        if self.disposed.borrow().contains(&id) {
            for row in next {
                Self::dispose(row);
            }
            return result.and_then(|_| Value::array([]));
        }
        self.lists.borrow_mut()[id] = Some(next);
        result
    }
}

fn is_source(items: &Value) -> bool {
    if items.length().ok().flatten().is_some() {
        return false;
    }
    let Ok(get) = items.get("get") else {
        return false;
    };
    let Ok(count) = items.get("count") else {
        return false;
    };
    get.kind() == 6 && count.as_number().is_some()
}

fn source_count(items: &Value) -> Result<usize, flow_kernel::element::PropError> {
    let count = items.get("count")?;
    Ok(count.as_number().unwrap_or(0.0).max(0.0) as usize)
}

fn source_get(items: &Value, index: usize) -> Result<Value, flow_kernel::element::PropError> {
    let get = items.get("get")?;
    get.call(&Value(0), &Value::array([Value::number(index as f64)])?)
}

fn source_changes(items: &Value) -> Result<Vec<Value>, flow_kernel::element::PropError> {
    let Ok(take) = items.get("takeChanges") else {
        return Ok(Vec::new());
    };
    if take.kind() != 6 {
        return Ok(Vec::new());
    }
    let list = take.call(&Value(0), &Value::array([])?)?;
    let n = list.length()?.unwrap_or(0);
    (0..n).map(|i| list.index(i)).collect()
}
