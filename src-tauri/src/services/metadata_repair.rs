//! Opt-in formatting and bounded dependency-structure repairs; originals stay untouched.
mod structure;
use crate::models::meta::PackageMeta;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAX_META_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Serialize)]
pub struct MetadataEdit {
    pub line: usize,
    pub column: usize,
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct MetadataRepair {
    pub changes: Vec<MetadataEdit>,
    pub dependency_count: usize,
    pub content_count: usize,
    pub structural: bool,
    pub missing_content: Vec<String>,
    pub preserved_dependency_count: usize,
    pub merged_dependency_count: usize,
    #[serde(skip)]
    pub text: String,
    #[serde(skip)]
    source_hash: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepairFailure {
    pub code: &'static str,
    pub detail: String,
}

fn failure(code: &'static str, detail: impl ToString) -> RepairFailure {
    RepairFailure {
        code,
        detail: detail.to_string(),
    }
}

// serde_json::Value normally keeps the last duplicate key. Reject duplicates at
// every depth before deserializing PackageMeta, including unrecognized fields.
struct UniqueValue(Value);

impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UniqueVisitor;
        impl<'de> Visitor<'de> for UniqueVisitor {
            type Value = UniqueValue;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON without duplicate keys")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut result = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if result.contains_key(&key) {
                        return Err(de::Error::custom(format!("duplicate key: {key}")));
                    }
                    result.insert(key, map.next_value::<UniqueValue>()?.0);
                }
                Ok(UniqueValue(Value::Object(result)))
            }
            fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
                let mut result = Vec::new();
                while let Some(value) = seq.next_element::<UniqueValue>()? {
                    result.push(value.0);
                }
                Ok(UniqueValue(Value::Array(result)))
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Null))
            }
        }
        deserializer.deserialize_any(UniqueVisitor)
    }
}

fn repair_text(original: &str) -> Result<(String, Vec<MetadataEdit>, PackageMeta), RepairFailure> {
    let bytes = original.as_bytes();
    let mut edits = Vec::new();
    let mut removed = HashSet::new();
    let mut in_string = false;
    let mut escaped = false;
    let mut previous = None;
    let start = if original.starts_with('\u{feff}') {
        edits.push(MetadataEdit {
            line: 1,
            column: 1,
            kind: "bom",
            name: None,
        });
        3
    } else {
        0
    };
    for i in start..bytes.len() {
        let b = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
                previous = Some(b'"');
            }
            continue;
        }
        if b == b'"' {
            in_string = true;
            continue;
        }
        if b == b',' {
            let next = bytes[i + 1..].iter().find(|b| !b.is_ascii_whitespace());
            // A comma after an opener/colon/another comma is a missing value,
            // not a trailing comma. Never erase that distinction.
            if matches!(next, Some(b'}' | b']')) && previous.is_some_and(|p| !b"{[:,".contains(&p))
            {
                removed.insert(i);
            }
        }
        if !b.is_ascii_whitespace() {
            previous = Some(b);
        }
    }
    // Locate edits in one pass, even for metadata with many dependencies.
    let (mut line, mut column) = (1, 1);
    for (offset, ch) in original.char_indices() {
        if removed.contains(&offset) {
            edits.push(MetadataEdit {
                line,
                column,
                kind: "trailingComma",
                name: None,
            });
        }
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    let text = String::from_utf8(
        bytes
            .iter()
            .enumerate()
            .filter(|(i, _)| *i >= start && !removed.contains(i))
            .map(|(_, b)| *b)
            .collect(),
    )
    .map_err(|e| failure("structure", e))?;
    let recovery = structure::recover(&text)?;
    let mut removed_offsets: Vec<_> = removed.into_iter().collect();
    removed_offsets.sort_unstable();
    for edit in recovery.edits {
        let mut offset = edit.offset + start;
        for removed in &removed_offsets {
            if *removed > offset {
                break;
            }
            offset += 1;
        }
        let prefix = &original[..offset];
        edits.push(MetadataEdit {
            line: prefix.bytes().filter(|b| *b == b'\n').count() + 1,
            column: prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1,
            kind: edit.kind,
            name: edit.name,
        });
    }
    let text = recovery.text;
    let value = serde_json::from_str::<UniqueValue>(&text)
        .map_err(|e| {
            failure(
                if e.to_string().contains("duplicate key:") {
                    "duplicateKey"
                } else {
                    "structure"
                },
                e,
            )
        })?
        .0;
    if !value.is_object() {
        return Err(failure("metadata", "meta.json must be an object"));
    }
    // Check nested dependency declarations as well as the root schema.
    fn check_dependencies(value: &Value) -> Result<(), RepairFailure> {
        if let Some(deps) = value.get("dependencies") {
            let deps = deps
                .as_object()
                .ok_or_else(|| failure("metadata", "dependencies must be an object"))?;
            for (name, dep) in deps {
                if !dep.is_object() {
                    return Err(failure("metadata", format!("invalid dependency: {name}")));
                }
                check_dependencies(dep)?;
            }
        }
        Ok(())
    }
    check_dependencies(&value)?;
    let meta = serde_json::from_value::<PackageMeta>(value).map_err(|e| failure("metadata", e))?;
    if edits.is_empty() {
        return Err(failure(
            "noSafeChanges",
            "No unambiguous formatting repair found",
        ));
    }
    Ok((text, edits, meta))
}

fn digest(path: &Path) -> Result<String, String> {
    let mut input = File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut buf = [0; 64 * 1024];
    loop {
        let n = input.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex::encode(hash.finalize()))
}

pub fn inspect(path: &Path) -> Result<MetadataRepair, RepairFailure> {
    let source_hash = digest(path).map_err(|e| failure("archive", e))?;
    let mut archive = zip::ZipArchive::new(File::open(path).map_err(|e| failure("archive", e))?)
        .map_err(|e| failure("archive", e))?;
    let mut original = String::new();
    {
        let entry = archive
            .by_name("meta.json")
            .map_err(|e| failure("archive", e))?;
        entry
            .take(MAX_META_BYTES + 1)
            .read_to_string(&mut original)
            .map_err(|e| failure("archive", e))?;
        if original.len() as u64 > MAX_META_BYTES {
            return Err(failure("metadata", "meta.json exceeds 16 MiB"));
        }
    }
    let (text, changes, meta) = repair_text(&original)?;
    let names: HashSet<_> = archive
        .file_names()
        .map(|name| name.replace('\\', "/"))
        .collect();
    // Preserve stale content-list entries and report them separately. The
    // ingestion command requires explicit acknowledgement before importing.
    let missing_content = meta
        .content_list
        .iter()
        .filter(|name| !names.contains(&name.replace('\\', "/")))
        .cloned()
        .collect();
    fn names_in_dependencies(
        dependencies: &serde_json::Map<String, Value>,
        names: &mut HashSet<String>,
    ) {
        for (name, record) in dependencies {
            names.insert(name.clone());
            if let Some(children) = record.get("dependencies").and_then(Value::as_object) {
                names_in_dependencies(children, names);
            }
        }
    }
    let mut dependency_names = HashSet::new();
    let root_dependencies = meta
        .dependencies
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    names_in_dependencies(&root_dependencies, &mut dependency_names);
    Ok(MetadataRepair {
        missing_content,
        structural: changes
            .iter()
            .any(|change| change.kind == "extraClosingBrace"),
        preserved_dependency_count: dependency_names.len(),
        merged_dependency_count: changes
            .iter()
            .filter(|change| change.kind == "mergeDependency")
            .count(),
        text,
        changes,
        source_hash,
        dependency_count: meta.dependencies.len(),
        content_count: meta.content_list.len(),
    })
}

pub struct PreparedCopy {
    pub path: PathBuf,
    directory: PathBuf,
}

impl Drop for PreparedCopy {
    fn drop(&mut self) {
        // Only these two task-owned paths; never recursively remove a temp tree.
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(&self.directory);
    }
}

pub fn prepare_copy(source: &Path, repair: &MetadataRepair) -> Result<PreparedCopy, String> {
    if digest(source)? != repair.source_hash {
        return Err("Source changed after repair preview; preview again".into());
    }
    let directory = std::env::temp_dir().join(format!(
        "vamlibrary-repair-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ));
    fs::create_dir(&directory).map_err(|e| e.to_string())?;
    let prepared = PreparedCopy {
        path: directory.join(source.file_name().ok_or("Invalid source filename")?),
        directory,
    };
    let output = File::options()
        .write(true)
        .create_new(true)
        .open(&prepared.path)
        .map_err(|e| e.to_string())?;
    let mut writer = zip::ZipWriter::new(output);
    let mut archive = zip::ZipArchive::new(File::open(source).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    writer.set_raw_comment(archive.comment().to_vec().into_boxed_slice());
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.name() == "meta.json" {
            writer
                .start_file(
                    "meta.json",
                    zip::write::SimpleFileOptions::default()
                        .compression_method(entry.compression()),
                )
                .map_err(|e| e.to_string())?;
            writer
                .write_all(repair.text.as_bytes())
                .map_err(|e| e.to_string())?;
        } else {
            writer.raw_copy_file(entry).map_err(|e| e.to_string())?;
        }
    }
    writer
        .finish()
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    // Read every entry to EOF: copying compressed bytes alone cannot prove CRCs.
    super::downloader::validate_var_file(&prepared.path)?;
    super::var_parser::parse_var_file(&prepared.path).map_err(|e| e.to_string())?;
    if digest(source)? != repair.source_hash {
        return Err("Source changed while preparing repaired copy; preview again".into());
    }
    Ok(prepared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_only_trailing_commas_and_keeps_strings_and_values() {
        let original = "\u{feff}{\"description\":\"text ,} and \\\",]\", \"dependencies\":{\"A.B.1\":{},},\"contentList\":[\"a\",],}";
        let (text, edits, meta) = repair_text(original).unwrap();
        assert_eq!(edits.len(), 4);
        assert_eq!(meta.dependencies.len(), 1);
        assert_eq!(meta.content_list, vec!["a"]);
        assert_eq!(meta.description.unwrap(), "text ,} and \",]");
        assert!(serde_json::from_str::<Value>(&text).is_ok());
        // Whitespace, key order and numbers are not reserialized.
        assert_eq!(
            repair_text("{\"unknown\":1.234567890123456789,}")
                .unwrap()
                .0,
            "{\"unknown\":1.234567890123456789}"
        );
    }

    #[test]
    fn rejects_ambiguous_structure_missing_values_and_duplicate_keys() {
        for text in [
            "{\"dependencies\":{}}},\"Other.Package.1\":{}}",
            "{\"dependencies\":{",
            "{\"x\":,}",
            "{\"x\":[,]}",
            "{\"x\":1,,}",
            "{\"dependencies\":null,}",
        ] {
            assert!(repair_text(text).is_err(), "{text}");
        }
        assert!(repair_text("{\"x\":{},}").is_ok());
        for text in [r#"{"x":{"same":1,"same":2},}"#, r#"{"x":1,"\u0078":1,}"#] {
            assert_eq!(repair_text(text).err().unwrap().code, "duplicateKey");
        }
    }

    #[test]
    fn edit_locations_follow_original_unicode_and_crlf_lines() {
        let (_, edits, _) = repair_text("{\r\n\"description\":\"中文\", \r\n}").unwrap();
        assert_eq!(edits[0].line, 2);
        assert_eq!(edits[0].column, 19);
    }

    #[test]
    fn formatting_and_structural_repairs_report_original_positions() {
        let source = "\u{feff}{\r\n\"dependencies\":{\r\n\"A.B.1\":{\"dependencies\":{},}\r\n}\r\n},\r\n\"C.D.1\":{}\r\n}\r\n}";
        let (_, edits, meta) = repair_text(source).unwrap();
        assert_eq!(meta.dependencies.len(), 2);
        assert_eq!(
            edits
                .iter()
                .filter(|e| e.kind == "extraClosingBrace")
                .map(|e| (e.line, e.column))
                .collect::<Vec<_>>(),
            vec![(4, 1), (5, 1)]
        );
    }

    #[test]
    #[ignore = "read-only local fixture; set VAM_REPAIR_TEST_FILE to the reported malformed VAR"]
    fn reported_structural_damage_repairs_copy_without_losing_dependencies_or_payloads() {
        let path = PathBuf::from(std::env::var("VAM_REPAIR_TEST_FILE").expect("fixture path"));
        let before = digest(&path).unwrap();
        let repair = inspect(&path).unwrap();
        assert!(repair.structural);
        assert_eq!(repair.dependency_count, 34);
        assert_eq!(repair.preserved_dependency_count, 129);
        assert_eq!(repair.merged_dependency_count, 51);
        assert_eq!(repair.missing_content.len(), 2);
        assert_eq!(
            repair
                .changes
                .iter()
                .filter(|edit| edit.kind == "extraClosingBrace")
                .map(|edit| edit.line)
                .collect::<Vec<_>>(),
            vec![909, 910]
        );
        let copy = prepare_copy(&path, &repair).unwrap();
        let mut original = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let mut repaired = zip::ZipArchive::new(File::open(&copy.path).unwrap()).unwrap();
        assert_eq!(original.len(), repaired.len());
        fn hash_reader(mut reader: impl Read) -> String {
            let mut hash = Sha256::new();
            let mut buf = [0; 64 * 1024];
            loop {
                let count = reader.read(&mut buf).unwrap();
                if count == 0 {
                    break;
                }
                hash.update(&buf[..count]);
            }
            hex::encode(hash.finalize())
        }
        for i in 0..original.len() {
            let entry = original.by_index(i).unwrap();
            if entry.name() == "meta.json" {
                continue;
            }
            let other = repaired.by_name(entry.name()).unwrap();
            assert_eq!(hash_reader(entry), hash_reader(other));
        }
        assert_eq!(digest(&path).unwrap(), before);
        println!("Repaired temporary copy: {} direct dependencies, {} unique names/versions, {} duplicate declarations merged; all other payload hashes unchanged", repair.dependency_count, repair.preserved_dependency_count, repair.merged_dependency_count);
    }

    fn archive(dir: &super::super::resource_files::tests::TestDir, meta: &str) -> PathBuf {
        let path = dir.0.join("Author.Scene.1.var");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for (name, bytes) in [
            ("meta.json", meta.as_bytes()),
            ("Saves/scene/demo.json", b"{\"scene\":\"unchanged\"}"),
        ] {
            zip.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    #[test]
    fn copy_preserves_original_and_payload_and_cleans_up_on_drop() {
        let dir = super::super::resource_files::tests::TestDir::new();
        let path = archive(
            &dir,
            r#"{"contentList":["Saves/scene/demo.json",],"dependencies":{"A.B.1":{},},}"#,
        );
        let before = fs::read(&path).unwrap();
        let repair = inspect(&path).unwrap();
        let copy = prepare_copy(&path, &repair).unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
        let mut source = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let mut output = zip::ZipArchive::new(File::open(&copy.path).unwrap()).unwrap();
        let mut a = Vec::new();
        let mut b = Vec::new();
        source
            .by_name("Saves/scene/demo.json")
            .unwrap()
            .read_to_end(&mut a)
            .unwrap();
        output
            .by_name("Saves/scene/demo.json")
            .unwrap()
            .read_to_end(&mut b)
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(output.len(), source.len());
        drop(output);
        let temp = copy.directory.clone();
        drop(copy);
        assert!(!temp.exists());
    }

    #[test]
    fn missing_content_is_reported_without_discarding_it_and_stale_source_is_rejected() {
        let dir = super::super::resource_files::tests::TestDir::new();
        let path = archive(&dir, r#"{"contentList":["missing.json",],}"#);
        let repair = inspect(&path).unwrap();
        assert_eq!(repair.missing_content, vec!["missing.json"]);
        assert!(
            repair.text.contains("missing.json"),
            "Do not hide missing payloads by deleting declarations"
        );
        let path = archive(&dir, r#"{"description":"one",}"#);
        let repair = inspect(&path).unwrap();
        archive(&dir, r#"{"description":"two",}"#);
        assert!(prepare_copy(&path, &repair)
            .err()
            .unwrap()
            .contains("changed"));
    }

    #[test]
    fn corrupt_payload_is_rejected_before_import() {
        let dir = super::super::resource_files::tests::TestDir::new();
        let path = archive(&dir, r#"{"dependencies":{},}"#);
        let offset = {
            let mut zip = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
            let offset = zip.by_name("Saves/scene/demo.json").unwrap().data_start();
            offset as usize
        };
        let mut bytes = fs::read(&path).unwrap();
        bytes[offset] ^= 1;
        fs::write(&path, bytes).unwrap();
        let repair = inspect(&path).unwrap();
        assert!(prepare_copy(&path, &repair).err().unwrap().contains("CRC"));
    }
}
