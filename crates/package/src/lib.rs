//! Reads and writes application packages: a ZIP with one XML file per object.
//!
//! The XML is the source of truth. Papillon never rebuilds an imported file:
//! edits replace only the bytes they change, so everything else survives.
pub mod edit;
pub mod icf;
pub mod lists;
pub mod new;
pub mod object;
mod row_security;
pub mod xml;
pub mod translations;

use anyhow::{bail, Context, Result};
pub use object::{parse_object, Object};
use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Read, Write};

/// Package folders that hold objects, in the order they should be imported.
pub const FOLDERS: &[&str] = &["groupType", "group", "datatype", "connectedSystem", "dataStore", "content", "processModelFolder", "recordType", "processModel", "tempoFeed", "taskReport", "tempoReport", "webApi", "portal", "site", "translationSet", "translationString", "aiSkill", "application"];

#[derive(Debug, Default)]
pub struct Package {
    pub objects: Vec<Object>,
    pub scripts: BTreeMap<String, String>,
    /// Document contents and anything else in the ZIP, by path.
    pub files: BTreeMap<String, Vec<u8>>,
    pub source_version: Option<String>,
    pub problems: Vec<Problem>,
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct Problem { pub error: bool, pub uuid: String, pub name: String, pub message: String }

// An XML object path makes older readers report the unknown root during inspection.
pub const ADMIN_SETTINGS: &str = "content/papillon-admin-console-settings.xml";
pub const RULE_TESTS: &str = "META-INF/papillon-tests.json";
const MAX_FILE: u64 = 256 << 20;
const MAX_TOTAL: u64 = 2 << 30;
const MAX_OBJECT: u64 = 16 << 20;

fn package_path(path: &str) -> Result<String> {
    let mut name = String::new();
    if !path.starts_with('/') && !path.contains('\\') && !path.chars().any(char::is_control) {
        for part in path.split('/').filter(|s| !matches!(*s, "" | ".")) {
            if part == ".." || part.as_bytes().get(1) == Some(&b':') {
                bail!("Invalid package path: parent or drive component")
            }
            if !name.is_empty() { name.push('/'); }
            name.push_str(part);
        }
    }
    if name.is_empty() { bail!("Invalid package path: use relative, printable file names") }
    Ok(name)
}

fn object_path(path: &str) -> bool {
    if !path.ends_with(".xml") && !path.ends_with(".xsd") { return false }
    let mut parts = path.split('/');
    let folder = parts.find(|x| FOLDERS.contains(x) || *x == "META-INF");
    folder.is_some_and(|f| f != "META-INF") && parts.count() == 1
}

pub fn read(bytes: &[u8]) -> Result<Package> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).context("This file isn't a ZIP package")?;
    if z.len() > 50_000 { bail!("This package has too many files") }
    let mut all = BTreeMap::new();
    let mut total = 0;
    for i in 0..z.len() {
        let f = z.by_index(i)?;
        if f.is_dir() { continue }
        let name = package_path(&f.name()?.replace('\\', "/"))?;
        if all.contains_key(&name) { bail!("Duplicate package path after normalization") }
        let limit = if object_path(&name) { MAX_OBJECT } else { MAX_FILE };
        let budget = limit.min(MAX_TOTAL - total);
        let mut v = vec![];
        let declared = f.size();
        if declared <= budget { f.take(budget + 1).read_to_end(&mut v)?; }
        let size = declared.max(v.len() as u64);
        if size > limit { bail!("{} exceeds {} MiB", name.escape_debug(), limit >> 20) }
        if size > budget { bail!("This package exceeds 2 GiB unpacked") }
        total += v.len() as u64;
        all.insert(name, v);
    }
    from_normalized_files(all)
}

#[test]
fn object_size_limit_reports_the_file() {
    let name = "content/large.xml";
    let bytes = write(&[(name.into(), " ".repeat((16 << 20) + 1))], &BTreeMap::new()).unwrap();
    assert!(read(&bytes).is_err_and(|e| e.to_string().contains("large.xml exceeds 16 MiB")));
}

#[test]
fn zip_accepts_dot_and_empty_parts() {
    let bytes = write(&[("./content//note.txt".into(), "hello".into()),
        ("./content/./x.xml".into(), "not XML".into())], &BTreeMap::new()).unwrap();
    let p = read(&bytes).unwrap();
    assert_eq!(p.files["content/note.txt"], b"hello");
    assert_eq!(p.problems[0].name, "content/x.xml");
}

#[test]
fn package_paths_must_stay_distinct() {
    for other in ["content\\one.xml", "folder/content/one.xml", "./content//one.xml"] {
        let bytes = write(&[("content/one.xml".into(), String::new()), (other.into(), String::new())], &BTreeMap::new()).unwrap();
        assert!(read(&bytes).is_err_and(|e| e.to_string().contains("Duplicate package path")), "{other}");
    }
}

#[test]
fn package_names_are_relative_and_printable() {
    for name in ["/content/a.xml", "C:/content/a.xml", "content/../a.xml", "content/a\n.xml", "./C:/content/a.xml", "./../content/a.xml"] {
        let result = from_files(BTreeMap::from([(name.into(), vec![])]));
        assert!(result.is_err_and(|e| e.to_string().contains("Invalid package path")), "{name:?}");
    }
    assert!(from_files(BTreeMap::from([("folder/content/été 1.xml".into(), vec![])])).is_ok());
}

/// Builds a package from already unpacked files, e.g. a folder under version control.
pub fn from_files(all: BTreeMap<String, Vec<u8>>) -> Result<Package> {
    let mut files = BTreeMap::new();
    for (path, data) in all {
        if files.insert(package_path(&path)?, data).is_some() { bail!("Duplicate package path after normalization") }
    }
    from_normalized_files(files)
}

fn from_normalized_files(all: BTreeMap<String, Vec<u8>>) -> Result<Package> {
    let mut p = Package::default();
    let mut seen = HashSet::new();
    let mut paths = HashSet::new();
    for (path, data) in all {
        let parts: Vec<&str> = path.split('/').collect();
        let at = parts.iter().position(|x| FOLDERS.contains(x) || *x == "META-INF");
        // Only the package's own top-level databaseScripts folder runs. SQL a vendor ships elsewhere (examples, rollbacks) is left alone
        if let Some(i) = (parts.first() == Some(&"databaseScripts") && parts.len() > 1).then_some(0).filter(|i| at.is_none_or(|j| *i < j)) {
            if path.to_ascii_lowercase().ends_with(".sql") {
                let name = parts[i+1..].join("/");
                if data.len() as u64 > MAX_OBJECT { bail!("{name} exceeds 16 MiB") }
                let sql = String::from_utf8(data).with_context(|| format!("{name} must be UTF-8"))?;
                if p.scripts.insert(name.clone(), sql).is_some() { bail!("Duplicate database script {name}") }
                continue
            }
        }
        let Some(at) = at else { continue };
        let rel = parts[at..].join("/");
        if !paths.insert(rel.clone()) { bail!("Duplicate package path after removing enclosing folders: {rel}") }
        if parts[at] == "META-INF" {
            if rel.ends_with("MANIFEST.MF") {
                p.source_version = String::from_utf8_lossy(&data).lines().find_map(|l| l.strip_prefix("Appian-Version:").map(|v| v.trim().to_string()));
            }
            p.files.insert(rel, data);
            continue;
        }
        if object_path(&rel) && rel != ADMIN_SETTINGS {
            if data.len() as u64 > MAX_OBJECT { bail!("{rel} exceeds 16 MiB") }
            let text = match String::from_utf8(data) { Ok(t) => t, Err(_) => { p.problems.push(Problem { error: true, uuid: String::new(), name: rel, message: "This file isn't UTF-8 text".into() }); continue } };
            match parse_object(&rel, &text) {
                Ok(o) => if seen.insert(o.uuid.clone()) { p.objects.push(o) } else { p.problems.push(Problem { error: false, uuid: o.uuid, name: o.name, message: "This object is in the package twice; the first one is used".into() }) },
                Err(e) => p.problems.push(Problem { error: true, uuid: String::new(), name: rel, message: e.to_string() }),
            }
        } else { p.files.insert(rel, data); }
    }
    if p.objects.is_empty() && p.scripts.is_empty() && p.problems.is_empty() && !p.files.contains_key(ADMIN_SETTINGS) { bail!("This ZIP has no application objects in it") }
    let order = |o: &Object| FOLDERS.iter().position(|f| o.path.starts_with(&format!("{f}/"))).unwrap_or(99);
    translations::join(&mut p.objects)?;
    p.objects.sort_by_key(order);
    Ok(p)
}

pub fn write(objects: &[(String, String)], files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>> {
    use std::borrow::Cow;
    let mut expanded = Vec::with_capacity(objects.len());
    for object in objects {
        if object.0.starts_with("translationSet/") {
            let (set, strings) = translations::split(&object.1)?;
            expanded.push(Cow::Owned((object.0.clone(), set)));
            expanded.extend(strings.into_iter().map(Cow::Owned));
        } else { expanded.push(Cow::Borrowed(object)); }
    }
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    let opt = zip::write::SimpleFileOptions::default();
    z.start_file("META-INF/MANIFEST.MF", opt)?;
    write!(z, "Manifest-Version: 1.0\r\nCreated-On: {}\r\nCreated-By: Papillon {}\r\n\r\n", chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ"), env!("CARGO_PKG_VERSION"))?;
    z.start_file("META-INF/export.log", opt)?;
    writeln!(z, "Success ({}):", expanded.len())?;
    for (path, _) in expanded.iter().map(|o| o.as_ref()) { writeln!(z, "{path}")? }
    for (path, text) in expanded.iter().map(|o| o.as_ref()) { z.start_file(path, opt)?; z.write_all(text.as_bytes())?; }
    for (path, data) in files { if path == RULE_TESTS || path == "META-INF/plugins.txt" || !path.starts_with("META-INF/") { z.start_file(path, opt)?; z.write_all(data)?; } }
    Ok(z.finish()?.into_inner())
}

#[test]
fn remote_skill_and_plugin_inventory_round_trip() {
    let xml = "<aiSkillRemoteHaul><remoteDesignObject><uuid>demo</uuid><name>Sorter</name><content>opaque</content></remoteDesignObject></aiSkillRemoteHaul>";
    let files = BTreeMap::from([("META-INF/plugins.txt".into(), b"example.plugin\r\n".to_vec()),
        (RULE_TESTS.into(), b"{}".to_vec()), ("META-INF/other".into(), vec![0])]);
    let archive = write(&[("aiSkill/demo.xml".into(), xml.into())], &files).unwrap();
    let p = read(&archive).unwrap();
    assert_eq!(p.objects[0].kind, "aiSkill");
    assert_eq!(p.objects[0].xml, xml);
    assert_eq!(p.files["META-INF/plugins.txt"], files["META-INF/plugins.txt"]);
    assert_eq!(p.files[RULE_TESTS], b"{}");
    assert!(!p.files.contains_key("META-INF/other"));
}

#[test]
fn console_settings_can_travel_alone_and_are_visible_to_older_readers() {
    let xml = r#"<papillonAdminConsoleSettings><setting name="tasks.email">"true"</setting></papillonAdminConsoleSettings>"#;
    let zip = write(&[], &BTreeMap::from([(ADMIN_SETTINGS.into(), xml.as_bytes().to_vec())])).unwrap();
    let p = read(&zip).unwrap();
    assert!(p.objects.is_empty() && p.problems.is_empty());
    assert_eq!(p.files[ADMIN_SETTINGS], xml.as_bytes());
    let old = parse_object(ADMIN_SETTINGS, xml).unwrap_err().to_string();
    assert!(old.contains("papillonAdminConsoleSettings") && old.contains("isn't an object Papillon knows"));
}
