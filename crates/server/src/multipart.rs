//! Each part is a text expression or a readable Document, in Designer order.
use crate::{documents, host::PHost, http};
use anyhow::{ensure, Context, Result};
use papillon_expr::Value;
use serde_json::Value as J;
use std::io::Write;

fn quoted(s: &str) -> Result<String> {
    ensure!(
        !s.is_empty() && !s.chars().any(char::is_control),
        "Invalid multipart name"
    );
    Ok(s.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn encode(
    h: &PHost,
    parts: &[J],
    expression: &J,
    ev: impl Fn(&J) -> papillon_expr::Result<Value>,
) -> Result<(String, Vec<u8>)> {
    // Existing Designer rows take precedence over a body retained from a different content type.
    let dynamic = if parts.is_empty() {
        ev(expression)?.items()
    } else {
        vec![]
    };
    ensure!(
        !parts.is_empty() || !dynamic.is_empty(),
        "Add at least one multipart field"
    );
    let boundary = format!("papillon{}", uuid::Uuid::new_v4().simple());
    let limit = h.app.cfg.int("upload.max-mb") as usize * 1024 * 1024;
    let mut body = vec![];
    let rows = parts.iter().map(|p| {
        Ok((
            p["name"].as_str().unwrap_or("").to_owned(),
            String::new(),
            ev(&p["value"])?,
        ))
    });
    let computed = dynamic.iter().map(|p| -> Result<_> {
        ensure!(
            p.field("#t").is_some_and(|v| v.to_text() == "httpFormPart"),
            "Body must return a!httpFormPart values"
        );
        let text = |key| p.field(key).map(Value::to_text).unwrap_or_default();
        Ok((
            text("name"),
            text("contentType"),
            p.field("value").context("Missing multipart value")?.clone(),
        ))
    });
    for part in rows.chain(computed) {
        let (name, mime, value) = part?;
        let name = quoted(&name)?;
        ensure!(
            mime.is_empty()
                || (mime.contains('/') && mime.is_ascii() && !mime.chars().any(char::is_control)),
            "Invalid multipart content type"
        );
        write!(
            body,
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\""
        )?;

        if let Value::Obj(o) = &value {
            ensure!(
                o.kind == "document" && http::can_download(h, &o.id)?,
                "Choose a document you can read"
            );
            let row =
                h.c.borrow_mut()
                    .query_opt(
                        "select name,ext,bytes,object_key,size from pp_document where id=$1",
                        &[&o.id],
                    )?
                    .context("Document not found")?;
            ensure!(
                row.get::<_, i64>(4) <= limit.saturating_sub(body.len()) as i64,
                "Multipart request too large"
            );
            let ext: String = row.get(1);
            let mut file: String = row.get(0);
            if !ext.is_empty() {
                file.push('.');
                file.push_str(&ext);
            }
            let file = quoted(&file.replace(['/', '\\'], "_"))?;
            let mime = if mime.is_empty() {
                "application/octet-stream"
            } else {
                &mime
            };
            write!(
                body,
                "; filename=\"{file}\"\r\nContent-Type: {mime}\r\n\r\n"
            )?;
            body.extend(documents::read(&h.app.cfg, &row, 2)?);
        } else {
            if !mime.is_empty() {
                write!(body, "\r\nContent-Type: {mime}")?;
            }
            write!(body, "\r\n\r\n{}", value.to_text())?;
        }
        body.extend_from_slice(b"\r\n");
        ensure!(body.len() <= limit, "Multipart request too large");
    }
    write!(body, "--{boundary}--\r\n")?;
    ensure!(body.len() <= limit, "Multipart request too large");
    Ok((format!("multipart/form-data; boundary={boundary}"), body))
}
