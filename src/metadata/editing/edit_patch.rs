use mongodb::bson::{Bson, DateTime, Document, doc};
use serde::{Deserialize, Deserializer};

/// One field of a partial update.
#[derive(Debug)]
pub enum Patch<T> {
    /// Field missing from the request: leave it alone.
    Keep,
    /// Field was `null` (or blank): remove it.
    Clear,
    /// Field has a value: set it.
    Set(T),
}

impl<T> Default for Patch<T> {
    fn default() -> Self {
        Patch::Keep
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Patch<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Serde only calls this when the field is present,
        // so `null` is the only way to get `Clear`.
        Ok(match Option::<T>::deserialize(d)? {
            Some(v) => Patch::Set(v),
            None => Patch::Clear,
        })
    }
}

impl Patch<String> {
    /// Trims the string; blank means clear.
    pub(crate) fn trimmed(self) -> Self {
        match self {
            Patch::Set(s) if s.trim().is_empty() => Patch::Clear,
            Patch::Set(s) => Patch::Set(s.trim().to_owned()),
            other => other,
        }
    }
}

impl<T: Into<Bson>> Patch<T> {
    pub(crate) fn apply(self, key: &str, set: &mut Document, unset: &mut Document) {
        match self {
            Patch::Keep => {}
            Patch::Clear => {
                unset.insert(key, "");
            }
            Patch::Set(v) => {
                set.insert(key, v);
            }
        }
    }
}
