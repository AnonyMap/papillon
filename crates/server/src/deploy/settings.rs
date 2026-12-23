//! The optional console object shares the package inspection and import transaction.
//! Resolve selections against the console allowlist before reading the source database.
use crate::{admin, config, db::Conn, store};
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use papillon_package::{xml, Package, ADMIN_SETTINGS};
use serde_json::{json, Value as J};
use std::collections::BTreeMap;

pub fn selection(j: &J) -> Result<Vec<String>> {
    let list: Vec<String> = serde_json::from_value(j.clone()).context("Choose a list of admin console settings")?;
    for key in &list {
        if !matches!(key.as_str(), "branding" | "calendars" | "css-profiles" | "settings") && !config::editable(key) {
            bail!("Unsupported admin console setting: {key}")
        }
    }
    Ok(list)
}

fn fixed(cfg: &config::Config, c: &mut Conn, key: &str) -> Result<bool> {
    Ok(cfg.source(key) != "Default" || c.query_opt("select 1 from pp_node where seen_at > now() - interval '30 seconds'
        and overrides->>$1::text in ('env','file') limit 1", &[&key])?.is_some())
}

fn calendar(key: &str, value: J) -> Result<J> {
    if value.as_object().is_some_and(|m| m.keys().any(|k| !matches!(k.as_str(), "days" | "start" | "end" | "holidays" | "zone" | "name"))) {
        bail!("Unknown business calendar field")
    }
    let name = if key == "calendar" { "Default" } else { value["name"].as_str().context("Give the calendar a name")? };
    let name = name.trim().to_owned();
    if key == "calendar" && value.get("name").is_some() { bail!("Use a named calendar key for a named calendar") }
    if admin::calendar_key(&name)? != key { bail!("Calendar name doesn't match {key}") }
    admin::check_calendar(key, &name, value)
}

pub(super) fn export(cfg: &config::Config, c: &mut Conn, selected: &[String]) -> Result<Vec<u8>> {
    let has = |name: &str| selected.iter().any(|s| s == name);
    let mut items = BTreeMap::<String, J>::new();
    if has("branding") {
        let brand = admin::branding(c)?;
        let (mut value, _) = admin::check_branding(&brand)?;
        if let Some(hash) = value.as_object_mut().unwrap().remove("logoHash") {
            let row = c.query_opt("select image from pp_logo where hash=$1", &[&hash.as_str().unwrap()])?
                .context("The logo changed. Export again")?;
            let bytes: Vec<u8> = row.get(0);
            value["logo"] = json!(format!("data:{};base64,{}", admin::image_type(&bytes)?, STANDARD.encode(bytes)));
        }
        items.insert("branding".into(), value);
    }
    if has("css-profiles") {
        items.insert("css-profiles".into(), admin::check_profiles(&admin::profiles(c)?)?);
    }
    if has("calendars") {
        items.insert("calendar".into(), json!(admin::calendar(c, "calendar")?));
        for row in c.query("select key,value from pp_setting where key like 'calendar.%'", &[])? {
            let key: String = row.get(0);
            let value = calendar(&key, row.get(1)).with_context(|| key.clone())?;
            items.insert(key, value);
        }
    }
    // Never copy effective values, generic pp_setting rows or server configuration.
    for &(key, _, _) in config::SETTINGS {
        if config::editable(key) && (has("settings") || has(key)) {
            if let Some(v) = cfg.saved(c, key)? {
                if !fixed(cfg, c, key)? { items.insert(key.into(), json!(v)); }
            }
        }
    }
    if items.is_empty() { bail!("No saved, editable settings to export. Check for server configuration overrides") }
    let mut text = String::from("<papillonAdminConsoleSettings>");
    for (key, value) in items {
        text.push_str(&format!("<setting name=\"{}\">{}</setting>", xml::esc_attr(&key), xml::esc(&value.to_string())));
    }
    text.push_str("</papillonAdminConsoleSettings>");
    if text.len() > 16 << 20 { bail!("Admin console settings exceed 16 MiB") }
    Ok(text.into_bytes())
}

fn parse(bytes: &[u8]) -> Result<BTreeMap<String, J>> {
    let doc = xml::doc(std::str::from_utf8(bytes)?)?;
    let root = doc.root_element();
    if !root.has_tag_name("papillonAdminConsoleSettings") { bail!("Unknown admin console settings format") }
    let mut items = BTreeMap::new();
    for node in root.children().filter(|n| n.is_element()) {
        let key = node.attribute("name").context("Missing admin console setting name")?;
        if !node.has_tag_name("setting") || node.children().count() != 1 || !node.first_child().is_some_and(|n| n.is_text())
            || key.is_empty() || key.chars().any(char::is_control) {
            bail!("Invalid admin console setting {key}")
        }
        let value = serde_json::from_str(node.text().unwrap_or("")).with_context(|| format!("Invalid value for {key}"))?;
        if items.insert(key.to_owned(), value).is_some() { bail!("Duplicate admin console setting {key}") }
    }
    if items.is_empty() { bail!("Empty admin console settings") }
    Ok(items)
}

// A JSON escape can introduce a NUL even though the XML reader forbids it.
// PostgreSQL cannot store that character in either the setting or its review.
fn contains_nul(value: &J) -> bool {
    match value {
        J::String(s) => s.contains('\0'),
        J::Array(list) => list.iter().any(contains_nul),
        J::Object(fields) => fields.iter().any(|(k, v)| k.contains('\0') || contains_nul(v)),
        _ => false,
    }
}

#[derive(Default)]
pub(super) struct Change {
    name: String,
    given: J,
    old: J,
    new: J,
    logo: Option<Vec<u8>>,
    revision: u64,
    save_default: bool,
    warning: Option<String>,
    error: Option<String>,
}

impl Change {
    fn unchanged(&self) -> bool { self.old == self.new && !self.save_default }

    /// `groups` are the ones the package brings, which don't exist here until it is imported.
    fn check(&mut self, cfg: &config::Config, c: &mut Conn, groups: &[String]) -> Result<()> {
        let value = self.given.clone();
        let key = self.name.as_str();
        if contains_nul(&value) { bail!("Remove the null character") }
        match key {
            "branding" => {
                let fields = value.as_object().context("Expected branding settings")?;
                for (name, v) in fields {
                    if !matches!(name.as_str(), "name" | "accentColor" | "backgroundColor" | "headerBackgroundColor" | "logo") || !v.is_string() {
                        bail!("Invalid branding field {name}")
                    }
                }
                self.old = admin::check_branding(&admin::branding(c)?)?.0;
                (self.new, self.logo) = admin::check_branding(&value)?;
            }
            "css-profiles" => {
                if value.as_object().is_some_and(|m| m.keys().any(|k| !matches!(k.as_str(), "default" | "profiles"))) {
                    bail!("Only the profile list and default can be imported")
                }
                let here = admin::profiles(c)?;
                self.revision = here["revision"].as_u64().context("Missing CSS revision")?;
                self.old = admin::check_profiles(&here)?;
                self.new = admin::check_profiles(&value)?;
            }
            "calendar" => {
                self.old = json!(admin::calendar(c, key)?);
                self.new = calendar(key, value)?;
            }
            _ if key.starts_with("calendar.") => {
                self.new = calendar(key, value)?;
                if let Some(row) = c.query_opt("select value from pp_setting where key=$1", &[&key])? {
                    self.old = calendar(key, row.get(0))?;
                }
            }
            _ if config::editable(key) => {
                let text = value.as_str().context("Enter a value")?;
                if fixed(cfg, c, key)? {
                    self.warning = Some("Skipped because server configuration fixes this setting".into());
                    self.new = value;
                    return Ok(())
                }
                // Explicitly saved defaults must survive a later export to a third environment.
                let saved = cfg.saved(c, key)?;
                self.old = json!(saved.as_deref().unwrap_or_else(|| cfg.get(key)));
                self.save_default = saved.is_none() && self.old == value;
                admin::check_setting(&mut **c, key, text, groups)?;
                self.new = value;
            }
            _ => bail!("Unsupported admin console setting"),
        }
        Ok(())
    }

    /// Scripts and objects come first, so somebody may have saved this setting since it was read.
    fn recheck(&mut self, cfg: &config::Config, c: &mut Conn) -> Result<()> {
        if self.name == "branding" { c.execute("select pg_advisory_xact_lock(7271004)", &[])?; }
        let config = format!("config.{}", self.name);
        c.query("select 1 from pp_setting where key in ($1,$2) for update", &[&self.name, &config])?;
        let mut now = Change { name: self.name.clone(), given: self.given.clone(), ..Default::default() };
        now.check(cfg, c, &[])?;
        if now.warning.is_none() && now.old != self.old { bail!("Somebody changed this setting during the import. Inspect the package again") }
        *self = now;
        Ok(())
    }

    fn write(&self, c: &mut Conn, by: &str, id: &str) -> Result<()> {
        let t = &mut **c;
        match self.name.as_str() {
            "branding" => admin::write_branding(t, &self.new, self.logo.as_deref(), by),
            "css-profiles" => admin::write_profiles(t, self.new.clone(), self.revision, by),
            key => {
                let (storage, action, target) = if config::editable(key) {
                    (format!("config.{key}"), "setting.change", key)
                } else if key == "calendar" || key.starts_with("calendar.") {
                    (key.into(), "calendar", self.new["name"].as_str().unwrap_or("Default"))
                } else { bail!("Unsupported admin console setting") };
                t.execute("insert into pp_setting values ($1,$2) on conflict (key) do update set value=$2", &[&storage, &self.new])?;
                store::audit(t, by, action, target, &format!("Package import {id}"))
            }
        }
    }

    pub(super) fn row(&self) -> J {
        let status = if self.error.is_some() { "FAILED" } else if self.warning.is_some() { "SKIPPED" }
            else if self.unchanged() { "UNCHANGED" } else if self.save_default { "SAVE DEFAULT" } else { "CHANGED" };
        json!({"name":self.name,"old":self.old,"new":self.new,"status":status,"warning":self.warning,"error":self.error})
    }
}

pub(super) fn inspect(cfg: &config::Config, c: &mut Conn, p: &Package) -> Result<Vec<Change>> {
    let Some(bytes) = p.files.get(ADMIN_SETTINGS) else { return Ok(vec![]) };
    let groups: Vec<String> = p.objects.iter().filter(|o| o.kind == "group").map(|o| o.uuid.clone()).collect();
    let mut changes = vec![];
    for (name, given) in parse(bytes).context("Admin console settings")? {
        let mut change = Change { name, given, ..Default::default() };
        if let Err(e) = change.check(cfg, c, &groups) { change.error = Some(format!("{e:#}")); }
        changes.push(change);
    }
    Ok(changes)
}

pub(super) fn apply(cfg: &config::Config, c: &mut Conn, changes: &mut [Change], by: &str, id: &str) -> Result<()> {
    for x in changes {
        if x.error.is_some() || x.warning.is_some() { continue }
        c.batch_execute("savepoint console_setting")?;
        let done = x.recheck(cfg, c).and_then(|()| if x.warning.is_some() || x.unchanged() { Ok(()) } else { x.write(c, by, id) });
        if let Err(e) = done {
            c.batch_execute("rollback to savepoint console_setting")?;
            x.error = Some(format!("{e:#}"));
        }
        c.batch_execute("release savepoint console_setting")?;
    }
    Ok(())
}

pub(super) fn report(changes: &[Change], errors: &mut Vec<J>, warnings: &mut Vec<J>, log: &mut Vec<String>, go: bool) -> (J, usize) {
    let (mut failed, mut skipped) = (0, 0);
    for x in changes {
        let key = &x.name;
        if let Some(e) = &x.error {
            failed += 1;
            errors.push(json!({"objectName":key,"objectUuid":null,"errorMessage":e}));
        } else if let Some(w) = &x.warning {
            skipped += 1;
            warnings.push(json!({"objectName":key,"objectUuid":null,"warningMessage":w}));
        } else if x.unchanged() {
            skipped += 1;
            log.push(format!("SKIPPED  setting {key}: no changes"));
        } else {
            log.push(format!("{:<8} setting {key}", if go { "IMPORTED" } else { "EXPECTED" }));
        }
    }
    let total = changes.len();
    (json!({"total":total,"imported":total-failed-skipped,"failed":failed,"skipped":skipped}), failed)
}

pub(super) fn invalid(changes: &[Change]) -> Option<&str> {
    changes.iter().find(|x| x.error.is_some()).map(|x| x.name.as_str())
}

#[test]
fn only_console_selections_are_supported() {
    assert!(selection(&json!(["branding","calendars","settings","css-profiles","tasks.email"])).is_ok());
    for &(key, _) in config::SECRETS {
        assert!(selection(&json!([key])).is_err(), "{key}");
    }
    for key in ["smtp.host", "password.history", "sso.oidc.client-id", "two-step", "config.tasks.email"] {
        assert!(selection(&json!([key])).is_err(), "{key}");
    }
}

#[test]
fn malformed_settings_name_the_entry() {
    for body in ["", "<value>123</value>", "broken", "1<extra/>"] {
        let text = format!(r#"<papillonAdminConsoleSettings><setting name="query.max-kb">{body}</setting></papillonAdminConsoleSettings>"#);
        assert!(parse(text.as_bytes()).unwrap_err().to_string().contains("query.max-kb"));
    }
    assert!(contains_nul(&json!({"profiles":[{"name":"a\0b"}]})));
}
