//! Runs against real exports when PAPILLON_CORPUS points at a folder of them.
//! They belong to other people, so they are never stored in this repository.
use std::{collections::BTreeMap, path::Path};
fn walk(d: &Path, root: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        if e.file_name() == ".git" || p.is_symlink() { continue }
        if p.is_dir() { walk(&p, root, out) } else if p.extension().is_some_and(|x| x == "xml" || x == "xsd") { out.insert(p.strip_prefix(root).unwrap().to_string_lossy().into(), std::fs::read(&p).unwrap()); }
    }
}
#[test] fn real_exports_parse() {
    let Ok(dir) = std::env::var("PAPILLON_CORPUS") else { eprintln!("PAPILLON_CORPUS not set; skipped"); return };
    let (mut decisions, mut integrations) = (0, 0);
    let (mut n, mut bad, mut exprs, mut badx) = (0, vec![], 0, vec![]);
    for repo in std::fs::read_dir(dir).unwrap().flatten() {
        let mut f = BTreeMap::new();
        walk(&repo.path(), &repo.path(), &mut f);
        // Two public repositories hold hand-written imitations, not real exports
        if ["raulogm077__Appian-Toolkit", "ramuhexware__Appian_Example_All_Patterns"].contains(&&*repo.file_name().to_string_lossy()) { continue }
        let Ok(p) = papillon_package::from_files(f) else { continue };
        n += p.objects.len();
        bad.extend(p.problems.iter().filter(|p| p.error).map(|p| format!("{}: {} {}", repo.file_name().to_string_lossy(), p.name, p.message)));
        for o in &p.objects {
            for k in ["definition", "expression", "listExpr", "titleExpr"] {
                if let Some(s) = o.data[k].as_str().filter(|s| !s.trim().is_empty()) { exprs += 1; if let Err(e) = papillon_expr::parse(s) { let at = e.span.map(|x| s.get(x.0.saturating_sub(40)..(x.1 + 20).min(s.len())).unwrap_or("").to_string()); badx.push(format!("{} {}: {e} near {at:?}", o.name, o.path)) } }
            }
            // An edit that changes nothing must leave the file identical
            if o.kind != "datatype" {
                let c = papillon_package::object::Change { name: Some(o.name.clone()), description: Some(o.description.clone()), ..Default::default() };
                assert_eq!(papillon_package::object::apply(o, &c).unwrap(), o.xml, "{}", o.path);
            }
            // Designer's editors must be able to write back what they read
            if o.kind == "decision" {
                let t = papillon_package::edit::decision(o.data["definition"].as_str().unwrap()).expect("a real decision table can be read");
                let x = papillon_package::parse_object(&o.path, &papillon_package::edit::set_decision(o, &t).unwrap()).unwrap();
                assert_eq!(papillon_package::edit::decision(x.data["definition"].as_str().unwrap()).unwrap(), t, "{}", o.path);
                decisions += 1;
            }
            if o.kind == "integration" && o.data["type"] == "system.http" {
                let (s, c) = (&o.data["shared"], &o.data["config"]);
                let mut j = serde_json::json!({ "write": o.data["write"], "connectedSystem": o.data["connectedSystem"] });
                for (k, from) in [("url", s), ("relativePath", s), ("method", c), ("body", c), ("parameters", c), ("headers", c), ("contentType", c)] { j[k] = from[k].clone(); }
                let x = papillon_package::edit::integration(&o.xml, &j).unwrap();
                let y = papillon_package::parse_object(&o.path, &x).unwrap();
                assert_eq!((&y.data["config"], &y.data["shared"]["url"]), (&o.data["config"], &o.data["shared"]["url"]), "{}", o.path);
                integrations += 1;
            }
        }
    }
    println!("{n} objects, {} unreadable; {exprs} expressions, {} unparsed; {decisions} decisions and {integrations} integrations rewritten", bad.len(), badx.len());
    bad.iter().chain(&badx).for_each(|b| println!("  {b}"));
    assert!(bad.is_empty() && badx.len() * 100 < exprs);
}
