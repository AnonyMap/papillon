//! Damaged packages: whatever is missing, empty, repeated or odd in an object's XML, reading it gives an object or an
//! error, never a crash. The changes are the same on every run.
use papillon_package::{edit, icf, new, object, read};

fn pick(seed: &mut u64, n: usize) -> usize {
    *seed ^= *seed << 13; *seed ^= *seed >> 7; *seed ^= *seed << 17;
    (*seed % n.max(1) as u64) as usize
}

/// One change to the XML that leaves it well-formed most of the time.
fn damage(xml: &str, seed: &mut u64) -> String {
    let doc = match roxmltree::Document::parse(xml) { Ok(d) => d, Err(_) => return xml.into() };
    let nodes: Vec<_> = doc.root_element().descendants().filter(|n| n.is_element()).collect();
    let n = nodes[pick(seed, nodes.len())];
    let (r, other) = (n.range(), nodes[pick(seed, nodes.len())].range());
    let odd = ["", "0", "-1", "99999999999999999999", "é\u{1F98B}", "null", "a/b//c", "{}", "[", "?list", "true", "1e400"][pick(seed, 12)];
    let mut s = xml.to_string();
    match pick(seed, 6) {
        0 => s.replace_range(r, ""),
        1 => s.insert_str(r.end, &xml[r]),
        2 => s.replace_range(r, &xml[other]),
        3 => if let Some(t) = n.children().find(|c| c.is_text()) { s.replace_range(t.range(), odd) },
        4 => if let Some(a) = n.attributes().next() { s.replace_range(a.range_value(), odd) },
        _ => { let mut at = pick(seed, s.len()); while !s.is_char_boundary(at) { at -= 1 } s.truncate(at) }
    }
    s
}

#[test]
fn a_damaged_object_is_an_error_not_a_crash() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let (mut tried, mut crashed) = (0, vec![]);
    for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples")).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "zip")) {
        let p = read(&std::fs::read(&f).unwrap()).unwrap();
        for o in &p.objects {
            for _ in 0..std::env::var("GARBLED_ROUNDS").map_or(12, |v| v.parse().unwrap()) {
                let mut xml = damage(&o.xml, &mut seed);
                if pick(&mut seed, 3) == 0 { xml = damage(&xml, &mut seed) }
                tried += 1;
                let r = std::panic::catch_unwind(|| {
                    let Ok(x) = object::parse_object(&o.path, &xml) else { return };
                    // What an import does next
                    let _ = object::keep_value(&x, o);
                    let _ = object::keep_value(o, &x);
                    let _ = icf::template(std::slice::from_ref(&x));
                    let _ = object::set_roles(&x.xml, &x.data["roles"]);
                    if x.kind == "application" { let _ = new::set_members(&x, &[]); }
                    if x.kind == "decision" { if let Some(t) = x.data["definition"].as_str().and_then(edit::decision) { let _ = edit::set_decision(&x, &t); } }
                    if x.kind == "processModel" { if let Ok(m) = papillon_process::parse(&x.xml) { let _ = papillon_process::write(&x.xml, &m); } }
                });
                if r.is_err() { crashed.push(format!("{} {} in {}", o.kind, o.name, f.display())); }
            }
        }
    }
    assert!(tried > 2000, "only {tried}");
    assert!(crashed.is_empty(), "{} of {tried} crashed: {:#?}", crashed.len(), &crashed[..crashed.len().min(10)]);
}

#[test]
fn a_damaged_zip_is_an_error_not_a_crash() {
    let zip = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/equipment-requests.zip")).unwrap();
    let mut seed = 42;
    for _ in 0..60 {
        let mut z = zip.clone();
        for _ in 0..1 + pick(&mut seed, 8) { let at = pick(&mut seed, z.len()); z[at] = pick(&mut seed, 256) as u8 }
        if pick(&mut seed, 3) == 0 { z.truncate(pick(&mut seed, zip.len())) }
        let _ = read(&z);
    }
}
