//! Recover a prematurely closed root dependency map without inventing fields.
//! Dependency declarations are merged as a union, never by last-value-wins.
use super::{failure, RepairFailure};
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Edit {
    pub offset: usize,
    pub kind: &'static str,
    pub name: Option<String>,
}

pub(super) struct Recovery {
    pub text: String,
    pub edits: Vec<Edit>,
}

// Borrow values verbatim: duplicate keys remain visible and numbers/unknown
// fields never pass through an f64 or a lossy Value reserialization.
struct Pairs<'a>(Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for Pairs<'de> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct ObjectVisitor;
        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = Pairs<'de>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry::<String, &'de RawValue>()? {
                    entries.push(entry);
                }
                Ok(Pairs(entries))
            }
        }
        d.deserialize_map(ObjectVisitor)
    }
}

struct Token {
    offset: usize,
    kind: u8,
    string: Option<String>,
}

fn tokens(text: &str) -> Result<Vec<Token>, RepairFailure> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        let kind = bytes[i];
        i += 1;
        let string = if kind == b'"' {
            let mut escaped = false;
            while i < bytes.len() {
                let b = bytes[i];
                i += 1;
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    break;
                }
            }
            Some(
                serde_json::from_str::<String>(&text[start..i])
                    .map_err(|e| failure("structure", e))?,
            )
        } else {
            if !b"{}[],:".contains(&kind) {
                while i < bytes.len()
                    && !bytes[i].is_ascii_whitespace()
                    && !b"{}[],:\"".contains(&bytes[i])
                {
                    i += 1;
                }
            }
            None
        };
        out.push(Token {
            offset: start,
            kind,
            string,
        });
    }
    Ok(out)
}

fn package_name(name: &str) -> bool {
    crate::services::package_identity::from_id(name).is_some()
}

/// Only this pattern is supported:
/// root.dependencies.<complete record> } } , <package name>: { ...
/// The last two braces closed dependencies and root prematurely. We retain
/// the record's own closing brace and every other token. Missing brackets,
/// arrays, arbitrary trailing text and other scopes are never guessed.
fn premature_closures(text: &str) -> Result<[usize; 2], RepairFailure> {
    let ts = tokens(text)?;
    let reject = || {
        failure(
            "structure",
            "No unique root dependency continuation was found",
        )
    };
    if ts.first().map(|t| t.kind) != Some(b'{') {
        return Err(reject());
    }
    let mut stack = Vec::new();
    let mut dependency_open = None;
    let mut dependency_close = None;
    let mut record_close = None;
    for (i, t) in ts.iter().enumerate() {
        match t.kind {
            b'{' | b'[' => {
                if stack == [0]
                    && i >= 2
                    && ts[i - 1].kind == b':'
                    && ts[i - 2].string.as_deref() == Some("dependencies")
                    && t.kind == b'{'
                {
                    if dependency_open.is_some() {
                        return Err(reject());
                    }
                    dependency_open = Some(i);
                }
                stack.push(i);
            }
            b'}' | b']' => {
                let open = stack.pop().ok_or_else(reject)?;
                if (t.kind == b'}') != (ts[open].kind == b'{') {
                    return Err(reject());
                }
                if Some(open) == dependency_open {
                    dependency_close = Some(i);
                } else if stack.last().copied() == dependency_open && t.kind == b'}' {
                    record_close = Some(i);
                }
                if stack.is_empty() {
                    if t.kind != b'}'
                        || i < 2
                        || dependency_close != Some(i - 1)
                        || record_close != Some(i - 2)
                        || ts.get(i + 1).map(|t| t.kind) != Some(b',')
                        || !ts
                            .get(i + 2)
                            .and_then(|t| t.string.as_deref())
                            .is_some_and(package_name)
                        || ts.get(i + 3).map(|t| t.kind) != Some(b':')
                        || ts.get(i + 4).map(|t| t.kind) != Some(b'{')
                    {
                        return Err(reject());
                    }
                    return Ok([ts[i - 1].offset, t.offset]);
                }
            }
            _ => {}
        }
    }
    Err(reject())
}

type Dependencies<'a> = BTreeMap<String, Record<'a>>;
type Paths = BTreeSet<Vec<String>>;

struct Record<'a> {
    raw: &'a RawValue,
    fields: BTreeMap<String, &'a RawValue>,
    dependencies: Option<Dependencies<'a>>,
    changed: bool,
}

fn object(raw: &RawValue) -> Result<Pairs<'_>, RepairFailure> {
    serde_json::from_str(raw.get()).map_err(|e| failure("metadata", e))
}

fn dependencies<'a>(
    raw: &'a RawValue,
    text: &str,
    path: &[String],
    before: &mut Paths,
    edits: &mut Vec<Edit>,
) -> Result<Dependencies<'a>, RepairFailure> {
    if path.len() > 64 {
        return Err(failure("metadata", "Dependency nesting is too deep"));
    }
    let mut result: Dependencies<'a> = BTreeMap::new();
    for (name, raw) in object(raw)?.0 {
        if !package_name(&name) {
            return Err(failure(
                "metadata",
                format!("Invalid dependency name: {name}"),
            ));
        }
        let mut child_path = path.to_vec();
        child_path.push(name.clone());
        before.insert(child_path.clone());
        let mut fields = BTreeMap::new();
        for (key, value) in object(raw)?.0 {
            if fields.insert(key.clone(), value).is_some() {
                return Err(failure(
                    "duplicateKey",
                    format!("Duplicate field in {name}: {key}"),
                ));
            }
        }
        let deps = fields
            .remove("dependencies")
            .map(|value| dependencies(value, text, &child_path, before, edits))
            .transpose()?;
        let changed = deps
            .as_ref()
            .is_some_and(|deps| deps.values().any(|dep| dep.changed));
        let record = Record {
            raw,
            fields,
            dependencies: deps,
            changed,
        };
        if let Some(existing) = result.get_mut(&name) {
            merge(existing, record, text, &name, edits)?;
        } else {
            result.insert(name, record);
        }
    }
    Ok(result)
}

fn merge<'a>(
    existing: &mut Record<'a>,
    incoming: Record<'a>,
    text: &str,
    name: &str,
    edits: &mut Vec<Edit>,
) -> Result<(), RepairFailure> {
    edits.push(Edit {
        offset: incoming.raw.get().as_ptr() as usize - text.as_ptr() as usize,
        kind: "mergeDependency",
        name: Some(name.to_string()),
    });
    for (field, value) in incoming.fields {
        if let Some(previous) = existing.fields.get(&field) {
            // Conservative equality preserves scalar precision and unknown
            // fields. Different values never select one side or invent a value.
            if previous.get() != value.get() {
                return Err(failure(
                    "dependencyConflict",
                    format!("Conflicting field for {name}: {field}"),
                ));
            }
        } else {
            existing.fields.insert(field, value);
        }
    }
    if let Some(deps) = incoming.dependencies {
        let target = existing.dependencies.get_or_insert_with(BTreeMap::new);
        for (key, record) in deps {
            if let Some(previous) = target.get_mut(&key) {
                merge(previous, record, text, &key, edits)?;
            } else {
                target.insert(key, record);
            }
        }
    }
    existing.changed = true;
    Ok(())
}

fn render_dependencies(deps: &Dependencies<'_>) -> String {
    let entries: Vec<_> = deps
        .iter()
        .map(|(name, record)| {
            let value = if record.changed {
                let mut fields: Vec<_> = record
                    .fields
                    .iter()
                    .map(|(key, raw)| {
                        format!("{}:{}", serde_json::to_string(key).unwrap(), raw.get())
                    })
                    .collect();
                if let Some(children) = &record.dependencies {
                    fields.push(format!(
                        "\"dependencies\":{}",
                        render_dependencies(children)
                    ));
                }
                format!("{{{}}}", fields.join(","))
            } else {
                record.raw.get().to_string()
            };
            format!("{}:{value}", serde_json::to_string(name).unwrap())
        })
        .collect();
    format!("{{{}}}", entries.join(","))
}

fn inventory(deps: &Dependencies<'_>, parent: &[String], paths: &mut Paths) {
    for (name, record) in deps {
        let mut path = parent.to_vec();
        path.push(name.clone());
        paths.insert(path.clone());
        if let Some(children) = &record.dependencies {
            inventory(children, &path, paths);
        }
    }
}

pub(super) fn recover(text: &str) -> Result<Recovery, RepairFailure> {
    let mut candidate = text.to_string();
    let mut edits = Vec::new();
    // Bounded, deterministic candidates; do not search arbitrary edits.
    for _ in 0..8 {
        if serde_json::from_str::<Pairs<'_>>(&candidate).is_ok() {
            break;
        }
        let offsets = premature_closures(&candidate)?;
        let mut bytes = candidate.into_bytes();
        for offset in offsets {
            bytes[offset] = b' '; // Keep offsets stable for the preview.
            edits.push(Edit {
                offset,
                kind: "extraClosingBrace",
                name: None,
            });
        }
        candidate = String::from_utf8(bytes).map_err(|e| failure("structure", e))?;
    }
    let root: Pairs<'_> = serde_json::from_str(&candidate).map_err(|e| failure("structure", e))?;
    let mut seen = BTreeSet::new();
    let mut root_dependencies = None;
    for (key, raw) in root.0 {
        if !seen.insert(key.clone()) {
            return Err(failure(
                "duplicateKey",
                format!("Duplicate root field: {key}"),
            ));
        }
        if key == "dependencies" {
            root_dependencies = Some(raw);
        }
    }
    let mut before = Paths::new();
    let mut result = candidate.clone();
    if let Some(raw) = root_dependencies {
        let deps = dependencies(raw, &candidate, &[], &mut before, &mut edits)?;
        let mut after = Paths::new();
        inventory(&deps, &[], &mut after);
        if before != after {
            return Err(failure(
                "dependencyConflict",
                "Dependency paths changed during merging",
            ));
        }
        if deps.values().any(|record| record.changed) {
            let start = raw.get().as_ptr() as usize - candidate.as_ptr() as usize;
            result.replace_range(start..start + raw.get().len(), &render_dependencies(&deps));
        }
    }
    Ok(Recovery {
        text: result,
        edits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn repairs_only_root_dependency_continuations_and_keeps_every_other_token() {
        let text = r#"{"description":"} }, \"Fake.Pkg.1\":{}","contentList":[],"dependencies":{"A.B.1":{"licenseType":"CC BY"}}},"C.D.latest":{"dependencies":{}}},"customOptions":{},"precise":1.234567890123456789}"#;
        let fixed = recover(text).unwrap();
        assert_eq!(
            fixed
                .edits
                .iter()
                .filter(|e| e.kind == "extraClosingBrace")
                .count(),
            2
        );
        assert!(fixed.text.contains(r#""precise":1.234567890123456789"#));
        let value: Value = serde_json::from_str(&fixed.text).unwrap();
        assert_eq!(value["dependencies"].as_object().unwrap().len(), 2);
        assert_eq!(value["customOptions"], json!({}));
        for (a, b) in text.bytes().zip(fixed.text.bytes()) {
            assert!(a == b || (a == b'}' && b == b' '));
        }
    }

    #[test]
    fn unions_nested_duplicates_without_overwriting_fields_versions_or_precision() {
        let text = r#"{"dependencies":{
          "A.B.1":{"licenseType":"CC BY","unknown":1.234567890123456789,"dependencies":{"C.D.1":{"dependencies":{"E.F.latest":{}}}}},
          "A.B.1":{"licenseType":"CC BY","credit":"author","dependencies":{"C.D.1":{"dependencies":{"E.F.2":{}}},"G.H.latest":{}}},
          "A.B.latest":{}
        }}"#;
        let fixed = recover(text).unwrap();
        assert_eq!(fixed.edits.len(), 2);
        assert!(fixed.text.contains("1.234567890123456789"));
        let value: Value = serde_json::from_str(&fixed.text).unwrap();
        let deps = &value["dependencies"];
        assert_eq!(deps.as_object().unwrap().len(), 2);
        assert_eq!(deps["A.B.1"]["credit"], "author");
        assert_eq!(deps["A.B.1"]["licenseType"], "CC BY");
        assert_eq!(
            deps["A.B.1"]["dependencies"]["C.D.1"]["dependencies"],
            json!({"E.F.latest": {}, "E.F.2": {}})
        );
        assert!(deps["A.B.1"]["dependencies"].get("G.H.latest").is_some());
    }

    #[test]
    fn refuses_conflicting_fields_and_duplicate_non_dependency_fields() {
        for text in [
            r#"{"dependencies":{"A.B.1":{"licenseType":"CC BY"},"A.B.1":{"licenseType":"CC BY-NC"}}}"#,
            r#"{"dependencies":{"A.B.1":{"unknown":9007199254740992},"A.B.1":{"unknown":9007199254740993}}}"#,
            r#"{"dependencies":{"A.B.1":{"dependencies":{"C.D.1":{"missing":"true"}}},"A.B.1":{"dependencies":{"C.D.1":{"missing":"false"}}}}}"#,
        ] {
            assert_eq!(recover(text).err().unwrap().code, "dependencyConflict");
        }
        for text in [
            r#"{"dependencies":{},"dependencies":{}}"#,
            r#"{"dependencies":{"A.B.1":{"licenseType":"CC BY","licenseType":"CC BY"}}}"#,
            r#"{"dependencies":{"A.B.1":{"dependencies":{},"dependencies":{}}}}"#,
        ] {
            assert_eq!(recover(text).err().unwrap().code, "duplicateKey");
        }
    }

    #[test]
    fn refuses_missing_brackets_arrays_unrelated_continuations_and_truncated_content() {
        for text in [
            r#"{"dependencies":{"A.B.1":{}}},"unknown":{}}}"#,
            r#"{"dependencies":{"A.B.1":{}}},"C.D.1":{"dependencies":{}}"#,
            r#"{"other":{"A.B.1":{}}},"C.D.1":{}}}"#,
            r#"{"dependencies":[{"A.B.1":{}}]},"C.D.1":{}}}"#,
            r#"{"dependencies":{}},"C.D.1":{}}}"#,
            r#"{"dependencies":{"A.B.1":{}}} arbitrary trailing text"#,
        ] {
            assert!(recover(text).is_err(), "{text}");
        }
    }
}
