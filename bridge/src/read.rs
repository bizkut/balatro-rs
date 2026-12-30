//! Reads JSON without panics; every error names the field.

use serde_json::Value;
use std::fmt::Display;

pub type Result<T> = std::result::Result<T, String>;

static NULL: Value = Value::Null;

/// A value and the way to it.
#[derive(Clone)]
pub struct Field<'a> {
    value: &'a Value,
    path: String,
}

impl<'a> Field<'a> {
    pub fn new(value: &'a Value) -> Self {
        Field {
            value,
            path: String::new(),
        }
    }

    /// The field with this name, `null` when there is none.
    pub fn get(&self, name: &str) -> Field<'a> {
        let dot = if self.path.is_empty() { "" } else { "." };
        Field {
            value: self.value.get(name).unwrap_or(&NULL),
            path: format!("{}{dot}{name}", self.path),
        }
    }

    pub fn is_null(&self) -> bool {
        self.value.is_null()
    }

    /// `None` when it is missing.
    pub fn some(self) -> Option<Self> {
        (!self.is_null()).then_some(self)
    }

    pub fn wrong(&self, expected: impl Display) -> String {
        let path = if self.path.is_empty() {
            "the state"
        } else {
            &self.path
        };
        if self.is_null() {
            return format!("{path} is missing ({expected})");
        }
        let mut text = self.value.to_string();
        if text.len() > 60 {
            text = text.chars().take(60).chain("...".chars()).collect();
        }
        format!("{path} is {text}, not {expected}")
    }

    pub fn number(&self) -> Result<f64> {
        self.value.as_f64().ok_or_else(|| self.wrong("a number"))
    }

    /// A whole number that fits into `T`.
    pub fn int<T: TryFrom<i64>>(&self) -> Result<T> {
        let number = self.value.as_f64().filter(|n| n.fract() == 0.0);
        let number = number.filter(|n| n.abs() <= 9_007_199_254_740_992.0);
        number
            .and_then(|n| T::try_from(n as i64).ok())
            .ok_or_else(|| self.wrong("a whole number of this kind"))
    }

    pub fn int_or<T: TryFrom<i64>>(&self, default: T) -> Result<T> {
        if self.is_null() {
            return Ok(default);
        }
        self.int()
    }

    pub fn number_or(&self, default: f64) -> Result<f64> {
        if self.is_null() {
            return Ok(default);
        }
        self.number()
    }

    /// Missing means no.
    pub fn flag(&self) -> Result<bool> {
        if self.is_null() {
            return Ok(false);
        }
        self.value
            .as_bool()
            .ok_or_else(|| self.wrong("true or false"))
    }

    pub fn text(&self) -> Result<&'a str> {
        self.value.as_str().ok_or_else(|| self.wrong("a text"))
    }

    /// Looks up a name of the game.
    pub fn named<T>(&self, find: impl FnOnce(&str) -> Option<T>, what: &str) -> Result<T> {
        self.value
            .as_str()
            .and_then(find)
            .ok_or_else(|| self.wrong(what))
    }

    /// The same, `None` when it is missing.
    pub fn maybe_named<T>(
        &self,
        find: impl FnOnce(&str) -> Option<T>,
        what: &str,
    ) -> Result<Option<T>> {
        if self.is_null() {
            return Ok(None);
        }
        self.named(find, what).map(Some)
    }

    /// Lua writes empty lists as objects.
    pub fn list(&self) -> Result<Vec<Field<'a>>> {
        let item = |(i, value)| Field {
            value,
            path: format!("{}[{}]", self.path, i + 1),
        };
        match self.value {
            Value::Array(list) => Ok(list.iter().enumerate().map(item).collect()),
            Value::Object(object) if object.is_empty() => Ok(Vec::new()),
            _ => Err(self.wrong("a list")),
        }
    }

    pub fn map<T>(&self, read: impl FnMut(&Field<'a>) -> Result<T>) -> Result<Vec<T>> {
        self.list()?.iter().map(read).collect()
    }
}
