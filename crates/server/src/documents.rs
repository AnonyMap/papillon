//! Current bytes stay in pp_document for existing links, processes and exports.
use crate::auth::Level;
use crate::db::Conn;
use crate::host::PHost;
use crate::http::{deny, Req, Resp};
use anyhow::{Context, Result};
use serde_json::json;

const HISTORY: &str = "select version,name,ext,size,coalesce(version_by,created_by) as by,coalesce(version_at,created_at) as at,bytes
    from pp_document where id=$1 union all select version,name,ext,size,by,at,bytes from pp_document_version where id=$1";

/// The caller holds the document row lock until commit.
fn replace(c: &mut Conn, id: &str, name: &str, ext: &str, bytes: &[u8], user: &str) -> Result<i32> {
    c.execute("insert into pp_document_version select id,version,name,ext,size,bytes,coalesce(version_by,created_by),coalesce(version_at,created_at)
        from pp_document where id=$1", &[&id])?;
    Ok(c.query_one("update pp_document set version=version+1,version_at=now(),version_by=$2,name=$3,ext=$4,size=$5,bytes=$6
        where id=$1 returning version", &[&id, &user, &name, &ext, &(bytes.len() as i64), &bytes])?.get(0))
}

pub fn import(c: &mut Conn, o: &papillon_package::Object, ext: &str, bytes: &[u8], user: &str) -> Result<()> {
    if c.execute("insert into pp_document(id,name,ext,size,folder,bytes,created_by) values ($1,$2,$3,$4,$5,$6,$7)
        on conflict (id) do nothing", &[&o.uuid, &o.name, &ext, &(bytes.len() as i64), &o.parent, &bytes, &user])? == 0 {
        let changed: bool = c.query_one("select ext<>$2 or bytes<>$3 from pp_document where id=$1 for update", &[&o.uuid, &ext, &bytes])?.get(0);
        if changed { replace(c, &o.uuid, &o.name, ext, bytes, user)?; }
        c.execute("update pp_document set name=$2,folder=$3 where id=$1", &[&o.uuid, &o.name, &o.parent])?;
    }
    Ok(())
}

pub fn versions(h: &PHost, id: &str, r: &Req, number: Option<&str>) -> Result<Resp> {
    let write = r.method == "POST";
    let mut c = h.c.borrow_mut();
    let sql = format!("select name,ext,version,created_by from pp_document where id=$1 {}", if write { "for update" } else { "" });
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
        let version = replace(&mut c, id, doc.get(0), &ext, &part.bytes, &h.user.username)?;
        crate::store::audit(&mut **c, &h.user.username, "document-version", id, &version.to_string())?;
        return Ok(Resp::json(json!({"id":id, "version":version})))
    }
    if let Some(n) = number {
        let sql = format!("select name,ext,bytes from ({HISTORY}) d where version=$2");
        let Some(row) = c.query_opt(&sql, &[&id, &n.parse::<i32>()?])? else { return deny(404, "Version not found") };
        return Ok(Resp::bytes("application/octet-stream", row.get(2)).file(&format!("{}.{}", row.get::<_, String>(0), row.get::<_, String>(1))))
    }
    let sql = format!("select version,size,by,at from ({HISTORY}) d order by version desc");
    Ok(Resp::json(json!(c.query(&sql, &[&id])?.iter().map(|x| json!({
        "version": x.get::<_, i32>(0), "size": x.get::<_, i64>(1), "by": x.get::<_, String>(2),
        "at": x.get::<_, chrono::DateTime<chrono::Utc>>(3)
    })).collect::<Vec<_>>())))
}
