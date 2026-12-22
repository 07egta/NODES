//! Shared syntax guard for the native port-file readers.

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::collections::HashSet;
use std::fmt;

const DUPLICATE_MEMBER: &str = "duplicate JSON object member";

/// The caller has already enforced the project byte limit.
pub(crate) fn validate(bytes: &[u8]) -> Result<(), String> {
    serde_json::from_slice::<UniqueJson>(bytes)
        .map(|_| ())
        .map_err(format_error)
}

/// Reject duplicate object members with the same syntax diagnosis and optional
/// typed detail that ordinary v1 decode and streaming decode share.
/// Non-duplicate syntax errors fall through to the caller's existing
/// error/version path.
pub(crate) fn reject_duplicates<T>(
    bytes: &[u8],
    typed: impl FnOnce() -> Result<T, String>,
) -> Result<(), String> {
    match validate(bytes) {
        Err(syntax) if is_duplicate_member(&syntax) => Err(explain(syntax, typed())),
        _ => Ok(()),
    }
}

pub(crate) fn format_error(error: serde_json::Error) -> String {
    format!("作品のJSONを安全に読み込めません: {error}")
}

pub(crate) fn is_duplicate_member(message: &str) -> bool {
    message.contains(DUPLICATE_MEMBER)
}

/// Keep the typed reader's own duplicate diagnosis (serde's "duplicate field
/// `id`", the graph's "duplicate node map key") beside the syntax guard's
/// position. The input is still rejected; this only explains which member.
pub(crate) fn explain<T>(syntax: String, typed: Result<T, String>) -> String {
    match typed {
        Err(detail) if detail.contains("duplicate") && !syntax.contains(&detail) => {
            format!("{syntax} ({detail})")
        }
        _ => syntax,
    }
}

// A bounded streaming syntax pass over the already size-checked source.
// Only keys in the current object are kept; value trees are not materialized.
// Escaped spellings are compared after JSON decoding. Serde's recursion
// limit remains enabled.
pub(crate) struct UniqueJson;
struct UniqueJsonVisitor;

impl<'de> Deserialize<'de> for UniqueJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(UniqueJsonVisitor)
    }
}

impl<'de> Visitor<'de> for UniqueJsonVisitor {
    type Value = UniqueJson;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("JSON without duplicate object members")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut keys = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !keys.insert(key) {
                return Err(de::Error::custom(DUPLICATE_MEMBER));
            }
            map.next_value::<UniqueJson>()?;
        }
        Ok(UniqueJson)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        while seq.next_element::<UniqueJson>()?.is_some() {}
        Ok(UniqueJson)
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(UniqueJson)
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(UniqueJson)
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(UniqueJson)
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(UniqueJson)
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(UniqueJson)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(UniqueJson)
    }
}
