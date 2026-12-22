//! Metadata and version history stay in PostgreSQL in either storage mode.
use crate::config::Config;
use crate::auth::Level;
use crate::db::Conn;
use crate::host::PHost;
use crate::http::{deny, Req, Resp};
use anyhow::{Context, Result};
use serde_json::json;

const HISTORY: &str = "select version,name,ext,size,coalesce(version_by,created_by) as by,coalesce(version_at,created_at) as at,bytes,object_key
    from pp_document where id=$1 union all select version,name,ext,size,by,at,bytes,object_key from pp_document_version where id=$1";


fn store<'a>(cfg: &Config, _c: &mut Conn, bytes: &'a [u8]) -> Result<(&'a [u8], Option<String>)> {
    #[cfg(not(target_arch = "wasm32"))]
    if cfg.get("documents.storage") == "s3" {
        return Ok((&[], Some(crate::s3::Store::new(cfg)?.put(&mut **_c, bytes)?)))
    }
    Ok((bytes, None))
}

/// Queries select bytes, object_key, size in adjacent columns.
pub fn read(cfg: &Config, row: &postgres::Row, i: usize) -> Result<Vec<u8>> {
    if let Some(key) = row.get::<_, Option<String>>(i + 1) {
        #[cfg(not(target_arch = "wasm32"))]
        return crate::s3::Store::new(cfg)?.get(&key, row.get(i + 2));
        #[cfg(target_arch = "wasm32")]
        anyhow::bail!("The browser sample cannot read S3 documents")
    }
    Ok(row.get(i))
}

/// Only read the document body or first slide. Never follow relationships,
/// render embedded markup, or extract files to disk.
pub fn excerpt(ext: &str, bytes: &[u8]) -> Option<String> { text(ext, bytes, 8192) }

/// The text of a Word, PowerPoint (first slide) or OpenDocument file, up to `limit` bytes.
pub fn text(ext: &str, bytes: &[u8], limit: usize) -> Option<String> {
    use std::io::{Cursor, Read};
    let part = match ext {
        "docx" => "word/document.xml",
        "pptx" => "ppt/slides/slide1.xml",
        "odt" | "odp" => "content.xml",
        _ => return None,
    };
    // Previews stay small; the full text for an AI skill may be larger
    let (max_xml, nodes, max_file): (u64, u32, usize) = if limit > 8192 { (8 << 20, 500_000, 16 << 20) } else { (1 << 20, 50_000, 8 << 20) };
    if bytes.len() > max_file { return None }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    if archive.len() > 2048 { return None }
    let file = archive.by_name(part).ok()?;
    if file.size() > max_xml { return None }
    let mut xml = String::new();
    file.take(max_xml + 1).read_to_string(&mut xml).ok()?;
    if xml.len() as u64 > max_xml { return None }
    papillon_package::xml::check_depth(&xml, crate::office::DEEPEST).ok()?;
    let options = roxmltree::ParsingOptions { nodes_limit: nodes, allow_dtd: false };
    let doc = roxmltree::Document::parse_with_options(&xml, options).ok()?;
    let mut out = String::new();
    let open_document = part == "content.xml";
    for n in doc.descendants() {
        match n.tag_name().name() {
            "p" | "h" if !out.is_empty() => out.push('\n'),
            "tab" => out.push('\t'),
            "br" | "line-break" => out.push('\n'),
            _ if n.is_text() && n.parent_element().is_some_and(|p| {
                let name = p.tag_name().name();
                if open_document { matches!(name, "p" | "h" | "span" | "a") } else { name == "t" }
            }) => out.push_str(n.text()?),
            _ => {}
        }
        if out.len() > limit {
            out.truncate(out.floor_char_boundary(limit));
            out.push('…');
            break;
        }
    }
    let text = out.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn insert(cfg: &Config, c: &mut Conn, id: &str, name: &str, ext: &str, folder: Option<&str>, bytes: &[u8], user: &str) -> Result<u64> {
    insert_scoped(cfg, c, id, name, ext, folder, bytes, user, None)
}

pub fn insert_scoped(cfg: &Config, c: &mut Conn, id: &str, name: &str, ext: &str, folder: Option<&str>, bytes: &[u8], user: &str, screen: Option<&str>) -> Result<u64> {
    // A document already here isn't uploaded again
    if c.query_opt("select 1 from pp_document where id=$1", &[&id])?.is_some() { return Ok(0) }
    let (data, key) = store(cfg, c, bytes)?;
    Ok(c.execute("insert into pp_document(id,name,ext,size,folder,bytes,created_by,object_key,portal_screen) values ($1,$2,$3,$4,$5,$6,$7,$8,$9)
        on conflict (id) do nothing", &[&id, &name, &ext, &(bytes.len() as i64), &folder, &data, &user, &key, &screen])?)
}

/// The caller holds the document row lock until commit.
fn replace(cfg: &Config, c: &mut Conn, id: &str, name: &str, ext: &str, bytes: &[u8], user: &str) -> Result<i32> {
    let (data, key) = store(cfg, c, bytes)?;
    c.execute("insert into pp_document_version(id,version,name,ext,size,bytes,by,at,object_key)
        select id,version,name,ext,size,bytes,coalesce(version_by,created_by),coalesce(version_at,created_at),object_key
        from pp_document where id=$1", &[&id])?;
    Ok(c.query_one("update pp_document set version=version+1,version_at=now(),version_by=$2,name=$3,ext=$4,size=$5,bytes=$6,object_key=$7
        where id=$1 returning version", &[&id, &user, &name, &ext, &(bytes.len() as i64), &data, &key])?.get(0))
}

/// Saves a file someone uploaded on a form as a new version of `target`. Like filing into a folder, it needs
/// Editor rights: on the folder the document is in or, for one that comes with an application, on the document,
/// as a designer. The document keeps its name, and the upload stays where the form refers to it.
pub fn upload_version(h: &PHost, target: &str, upload: &str) -> Result<()> {
    let refused = || anyhow::anyhow!(if h.portal_screen.borrow().is_some() { "This form can't save files: the portal's service account needs Editor rights on the document to replace" }
        else { "You can't save a new version of this document. Ask for Editor rights on it" });
    let found = h.c.borrow_mut().query_opt("select ext,folder from pp_document where id=$1 and portal_screen is null", &[&target])?;
    let Some(doc) = found else { return Err(refused()) };
    let folder: Option<String> = doc.get(1);
    let allowed = if let Some(o) = h.reg.get(target) { o.kind == "document" && h.user.designer() && h.can(&o) >= Level::Editor }
        else { h.user.admin() || folder.as_deref().is_some_and(|f| h.can_add_to(f, true).is_ok()) };
    // Inside a portal, never a file another visitor sent, though the same service account filed it
    let theirs = crate::http::portal_origin(h, target)?.zip(crate::http::portal_here(h)?).is_some_and(|(from, here)| from != here);
    if !allowed || theirs { return Err(refused()) }
    let ext: String = doc.get(0);
    let mut c = h.c.borrow_mut();
    // Again under the lock: it may have moved, or been replaced, since the check
    let Some(now) = c.query_opt("select name,folder from pp_document where id=$1 and portal_screen is null for update", &[&target])?.filter(|r| r.get::<_, Option<String>>(1) == folder) else { return deny(409, "This document changed. Reload before continuing") };
    let file = c.query_one("select ext,bytes,object_key,size from pp_document where id=$1", &[&upload])?;
    if !file.get::<_, String>(0).eq_ignore_ascii_case(&ext) { return deny(400, format!("Choose a .{ext} file, like the document it replaces")) }
    let bytes = read(&h.app.cfg, &file, 1)?;
    let version = replace(&h.app.cfg, &mut c, target, now.get(0), &ext, &bytes, &h.user.username)?;
    c.execute("update pp_document set version_of=$2 where id=$1", &[&upload, &target])?;
    crate::store::audit(&mut **c, &h.user.username, "document-version", target, &version.to_string())
}

pub fn matches(c: &mut Conn, id: &str, ext: &str, bytes: &[u8]) -> Result<bool> {
    use sha2::{Digest, Sha256};
    let key = format!("documents/{:x}", Sha256::digest(bytes));
    Ok(c.query_opt("select 1 from pp_document where id=$1 and portal_screen is null and ext=$2 and (object_key=$3 or (object_key is null and bytes=$4))",
        &[&id, &ext, &key, &bytes])?.is_some())
}

pub fn import(cfg: &Config, c: &mut Conn, o: &papillon_package::Object, ext: &str, bytes: &[u8], user: &str) -> Result<()> {
    if insert(cfg, c, &o.uuid, &o.name, ext, o.parent.as_deref(), bytes, user)? == 0 {
        c.query_one("select 1 from pp_document where id=$1 and portal_screen is null for update", &[&o.uuid])?;
        if !matches(c, &o.uuid, ext, bytes)? { replace(cfg, c, &o.uuid, &o.name, ext, bytes, user)?; }
        c.execute("update pp_document set name=$2,folder=$3 where id=$1", &[&o.uuid, &o.name, &o.parent])?;
    }
    Ok(())
}

pub fn versions(h: &PHost, id: &str, r: &Req, number: Option<&str>) -> Result<Resp> {
    let write = r.method == "POST";
    let mut c = h.c.borrow_mut();
    let sql = format!("select name,ext,version,created_by from pp_document where id=$1 and portal_screen is null {}", if write { "for update" } else { "" });
    let Some(doc) = c.query_opt(&sql, &[&id])? else { return deny(404, "Document not found") };
    // A reference in a task or record grants only the current file.
    if let Some(o) = h.reg.get(id) {
        let level = if write { Level::Editor } else { Level::Viewer };
        if o.kind != "document" || !h.user.designer() || h.can(&o) < level { return deny(403, "No access to these versions") }
    } else if !h.user.admin() && (write || doc.get::<_, String>(3) != h.user.username || c.query_opt("select 1 from pp_object where uuid=$1", &[&id])?.is_some()) {
        // An uploaded file may already be evidence on a record or task that others rely on, so only administrators replace it
        return deny(403, "No access to these versions")
    }
    if write {
        let [part] = r.parts.as_slice() else { return deny(400, "Choose one file") };
        let filename = part.file.as_deref().context("Choose a file")?;
        let ext: String = doc.get(1);
        if !filename.rsplit_once('.').map_or("", |p| p.1).eq_ignore_ascii_case(&ext) {
            return deny(400, "Use the same file extension as the original document")
        }
        if let Some(v) = r.q("version") {
            if v.parse::<i32>()? != doc.get::<_, i32>(2) { return deny(409, "A newer version was uploaded. Reload before continuing") }
        }
        let version = replace(&h.app.cfg, &mut c, id, doc.get(0), &ext, &part.bytes, &h.user.username)?;
        crate::store::audit(&mut **c, &h.user.username, "document-version", id, &version.to_string())?;
        return Ok(Resp::json(json!({"id":id, "version":version})))
    }
    if let Some(n) = number {
        let sql = format!("select name,ext,bytes,object_key,size from ({HISTORY}) d where version=$2");
        let Some(row) = c.query_opt(&sql, &[&id, &n.parse::<i32>()?])? else { return deny(404, "Version not found") };
        return Ok(Resp::bytes("application/octet-stream", read(&h.app.cfg, &row, 2)?).file(&format!("{}.{}", row.get::<_, String>(0), row.get::<_, String>(1))))
    }
    let sql = format!("select version,size,by,at from ({HISTORY}) d order by version desc");
    Ok(Resp::json(json!(c.query(&sql, &[&id])?.iter().map(|x| json!({
        "version": x.get::<_, i32>(0), "size": x.get::<_, i64>(1), "by": x.get::<_, String>(2),
        "at": x.get::<_, chrono::DateTime<chrono::Utc>>(3)
    })).collect::<Vec<_>>())))
}
