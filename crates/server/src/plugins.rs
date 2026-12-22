//! AppMarket-compatible operations. Keep access checks in the native host.
use crate::{auth::Level, host::PHost};
use anyhow::{ensure, Result};
use papillon_expr::Value;
use std::collections::{HashMap, HashSet};

// Runtime children inherit read access from their parent. Unfiled trees
// remain private. This never grants document download or write access.
pub fn visible_folder(h: &PHost, root: &str) -> Result<bool> {
    Ok(visible_depth(h, root)?.is_some())
}

// Count the starting folder too. Descending into a runtime child uses one
// more of the 64 checks unless its creator grants a shorter path.
fn visible_depth(h: &PHost, root: &str) -> Result<Option<usize>> {
    let mut id = root.to_owned();
    for depth in 1..=64 {
        if let Some(rt) = id.strip_prefix("record:") {
            return Ok(h.record_folder(&Value::text(rt)).is_ok().then_some(depth))
        }
        if let Some(o) = h.reg.get(&id) {
            return Ok((matches!(o.kind.as_str(), "folder" | "documentFolder" | "communityKnowledgeCenter" | "knowledgeCenter")
                && h.can(&o) >= Level::Viewer).then_some(depth))
        }
        let row = h.c.borrow_mut().query_opt("select parent,created_by from pp_folder where id=$1", &[&id])?;
        let Some(row) = row else { return Ok(None) };
        if h.ours(row.get(1))? { return Ok(Some(depth)) }
        let Some(parent) = row.get::<_, Option<String>>(0) else { return Ok(None) };
        id = parent;
    }
    Ok(None)
}

/// How many entries a browser column lists before it says there are more.
const COLUMN: usize = 500;

/// What a folder or group holds, for the browser components: folders or groups first, then documents or people, each by name.
pub fn browse(h: &PHost, parent: &str, kinds: &[&str]) -> Result<(Vec<(Value, String)>, bool)> {
    let mut found = vec![];
    if kinds.contains(&"group") {
        let rows = h.c.borrow_mut().query(
            "select m.member, m.is_group, trim(u.first_name || ' ' || u.last_name) from pp_members m left join pp_user u on not m.is_group and lower(u.username)=lower(m.member) where m.grp=$1",
            &[&parent],
        )?;
        for r in rows {
            let (id, group): (String, bool) = (r.get(0), r.get(1));
            let name = if group { h.reg.get(&id).map(|o| o.name.clone()) } else { r.get::<_, Option<String>>(2).filter(|n| !n.is_empty()) };
            let kind = if group { "group" } else { "user" };
            if kinds.contains(&kind) { found.push((!group, name.unwrap_or_else(|| id.clone()), kind, id)) }
        }
    } else if visible_folder(h, parent)? {
        for r in h.c.borrow_mut().query("select id,name from pp_folder where parent=$1", &[&parent])? {
            found.push((false, r.get(1), "folder", r.get(0)));
        }
        if kinds.contains(&"document") {
            for r in h.c.borrow_mut().query("select id,name from pp_document where folder=$1", &[&parent])? {
                found.push((true, r.get(1), "document", r.get(0)));
            }
        }
        for o in h.reg.all().filter(|o| o.parent.as_deref() == Some(parent)) {
            let document = o.kind == "document";
            if (document && kinds.contains(&"document") || matches!(o.kind.as_str(), "folder" | "documentFolder")) && h.can(&o) >= Level::Viewer {
                found.push((document, o.name.clone(), if document { "document" } else { "folder" }, o.uuid.clone()));
            }
        }
    }
    found.sort_by_cached_key(|(leaf, name, _, id)| (*leaf, name.to_lowercase(), id.to_lowercase()));
    found.dedup_by(|a, b| a.2 == b.2 && a.3.eq_ignore_ascii_case(&b.3));
    let mut out = vec![];
    for (_, name, kind, id) in found {
        // Download rights can take several queries, so they're checked for what is listed and no further
        if kind == "document" && h.reg.get(&id).is_none() && !crate::http::can_download(h, &id)? { continue }
        if out.len() == COLUMN { return Ok((out, true)) }
        out.push((Value::obj(kind, id), name));
    }
    Ok((out, false))
}

/// The folders from just below `root` down to `folder`; None when it isn't in there or can't be seen.
pub fn folder_path(h: &PHost, root: &str, folder: &str) -> Result<Option<Vec<Value>>> {
    let (mut id, mut path) = (folder.to_owned(), vec![]);
    for _ in 0..64 {
        if id == root { path.reverse(); return Ok(Some(path)) }
        if !visible_folder(h, &id)? { return Ok(None) }
        path.push(Value::obj("folder", &id));
        let parent = match h.reg.get(&id) {
            Some(o) => o.parent.clone(),
            None => h.c.borrow_mut().query_opt("select parent from pp_folder where id=$1", &[&id])?.and_then(|r| r.get(0)),
        };
        let Some(parent) = parent else { return Ok(None) };
        id = parent;
    }
    Ok(None)
}

pub fn content(h: &PHost, name: &str, args: &[Value]) -> Result<Value> {
    let folders = matches!(name, "getsubfoldersfromfolder" | "findfoldersbyname");
    let find = name.starts_with("find");
    let reverse = find && matches!(args.get(1), Some(Value::Obj(o)) if o.kind == "folder");
    let (root_key, name_key) = if reverse { (1, 0) } else { (0, 1) };
    let root = args.get(root_key).map(Value::to_text).unwrap_or_default();
    let needle =
        if find { args.get(name_key).map(Value::to_text).unwrap_or_default().to_lowercase() } else { String::new() };
    let recursive = args.get(if find { 2 } else { 1 }).is_some_and(Value::truthy);
    let Some(depth) = visible_depth(h, &root)? else { return Ok(Value::list(vec![])) };
    let mut level = HashMap::from([(root.clone(), depth)]);
    let mut seen = HashSet::from([root]);
    let mut found = vec![];
    let mut budget = 10000;
    while !level.is_empty() {
        let parents: Vec<_> = level.keys().cloned().collect();
        let mut next = HashMap::new();
        let mut visit = |folder: bool, child: String, label: String, depth: Option<usize>, granted: bool| -> Result<()> {
            budget -= 1;
            ensure!(budget >= 0, "Folder search exceeds 10000 entries");
            if folder {
                let Some(depth) = depth else { return Ok(()) };
                if recursive && seen.insert(child.clone()) { next.insert(child.clone(), depth); }
            }
            if folder == folders {
                let label = label.to_lowercase();
                if label.contains(&needle) && (folder || granted || crate::http::can_download(h, &child)?) {
                    found.push((label, child));
                }
            }
            Ok(())
        };
        // Read siblings together. Release the connection before a record
        // folder or an indirect document grant needs another query.
        if folders || recursive {
            let rows = h.c.borrow_mut().query("select id,name,created_by,parent from pp_folder where parent=any($1) limit 10001", &[&parents])?;
            for row in rows {
                let child: String = row.get(0);
                let depth = if child.starts_with("record:") || h.reg.get(&child).is_some() { visible_depth(h, &child)? }
                    else if h.ours(row.get(2))? { Some(1) }
                    else { Some(level[row.get::<_, &str>(3)] + 1).filter(|d| *d <= 64) };
                visit(true, child, row.get(1), depth, false)?;
            }
        }
        if !folders {
            let rows = h.c.borrow_mut().query("select id,name,created_by,portal_screen is null and from_portal is null
                from pp_document where folder=any($1) limit 10001", &[&parents])?;
            for row in rows {
                // Only ordinary uploads have an unconditional owner/admin grant.
                // Leave portal isolation and indirect grants to can_download.
                let child: String = row.get(0);
                let granted = row.get::<_, bool>(3) && h.reg.get(&child).is_none()
                    && (h.user.admin() || h.user.username.eq_ignore_ascii_case(row.get(2)));
                visit(false, child, row.get(1), None, granted)?;
            }
        }
        for o in h.reg.all().filter(|o| o.parent.as_ref().is_some_and(|p| level.contains_key(p))) {
            if matches!(o.kind.as_str(), "folder" | "documentFolder" | "document") && h.can(o) >= Level::Viewer {
                visit(o.kind != "document", o.uuid.clone(), o.name.clone(), Some(1), false)?;
            }
        }
        level = next;
    }
    found.sort();
    let mut ids = HashSet::new();
    Ok(Value::list(
        found
            .into_iter()
            .filter(|(_, id)| ids.insert(id.clone()))
            .map(|(_, id)| {
                if name == "getdocumentinternalidsfromfolder" {
                    Value::text(id)
                } else {
                    Value::obj(if folders { "folder" } else { "document" }, id)
                }
            })
            .collect(),
    ))
}

pub const STEPS: &[&str] =
    &["Import CSV to Database", "Import Excel to Database", "Merge Excel Documents", "Deactivate Users", "Reactivate Users"];

pub fn step(kind: &str) -> Option<&'static str> {
    let key = kind.rsplit(".smart-services.").next()?.to_ascii_lowercase().replace([' ', '-', '_'], "");
    match key.as_str() {
        "importcsvtodatabase" | "importcsvtodb" => Some("ImportCSVtoDB"),
        "importexceltodatabase" | "importexceltodb" => Some("ImportExceltoDB"),
        "mergeexceldocuments" => Some("MergeExcelDocuments"),
        "deactivateusers" => Some("DeactivateUsers"),
        "reactivateusers" => Some("ReactivateUsers"),
        _ => None,
    }
}

// User profile fields mirror user(). SQL identifiers come from this fixed list.
pub fn users(h: &PHost, name: &str, args: &[Value]) -> Result<Value> {
    let get = |i: usize| args.get(i).map(Value::items).unwrap_or_default();
    let (fields, ops, values) = if name == "usersearch" || args.len() == 1 {
        (get(0), get(1), get(2))
    } else if matches!(args.get(1), Some(Value::Int(3))) {
        (vec![Value::text("email")], get(2), get(0))
    } else {
        (get(0), get(2), get(1))
    };
    let active = name != "getdeactivatedusersby";
    let mut sql = "select username from pp_user where active=$1".to_string();
    let mut terms = vec![];
    if ops.is_empty() && values.is_empty() {
        ensure!(fields.len() <= 1, "Choose a search string");
        sql.push_str(" and strpos(lower(username||' '||first_name||' '||last_name||' '||email),lower($2))>0");
        terms.push(fields.first().map(Value::to_text).unwrap_or_default());
    } else {
        ensure!(
            fields.len() <= 16 && fields.len() == ops.len() && fields.len() == values.len(),
            "Match each user property with one operator and value"
        );
        for (i, field) in fields.iter().enumerate() {
            let col = match field.to_text().to_lowercase().as_str() {
                "username" => "username",
                "firstname" => "first_name",
                "lastname" => "last_name",
                "department" => "department",
                "email" => "email",
                _ => anyhow::bail!("Unknown user property"),
            };
            let bind = i + 2;
            match ops[i].to_text().as_str() {
                "1" => sql.push_str(&format!(" and lower({col})=lower(${bind})")),
                "2" => sql.push_str(&format!(" and strpos(lower({col}),lower(${bind}))>0")),
                _ => anyhow::bail!("Use 1 for equals or 2 for contains"),
            }
            terms.push(values[i].to_text());
        }
    }
    sql.push_str(" order by username limit 1000");
    let mut params: Vec<&(dyn postgres::types::ToSql + Sync)> = vec![&active];
    for term in &terms {
        params.push(term);
    }
    Ok(Value::list(
        h.c.borrow_mut().query(&sql, &params)?.iter().map(|r| Value::obj("user", r.get::<_, String>(0))).collect(),
    ))
}
