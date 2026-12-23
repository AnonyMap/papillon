//! References are resolved in the input workbook, never against another input.
use super::*;
use std::cell::Cell;

#[derive(Default)]
pub(super) struct Ranges {
    pub theme: Option<Theme>,
    pub sheet: Option<usize>,
    pub dxfs: std::ops::Range<usize>,
    pub omitted: Cell<bool>,
    pub sheets: HashMap<String,usize>,
    pub ids: HashMap<(Option<usize>,String),usize>,
    pub names: Vec<String>,
    pub dropped: HashSet<usize>,
}

impl Source<'_> {
    pub(super) fn define(&mut self, root: Node, book: &mut Book) -> Result<()> {
        for (i,n) in root.descendants().filter(|n| n.has_tag_name("sheet")).enumerate() {
            self.ranges.sheets.insert(n.attribute("name").unwrap().to_lowercase(),i);
        }
        let mut defs = vec![];
        let nodes = root.children().filter(|n| n.has_tag_name("definedNames"))
            .flat_map(|n| n.children().filter(|x| x.has_tag_name("definedName")));
        // A generated suffix must not shadow another local or global name.
        let original: HashSet<_> = nodes.clone().filter_map(|n| n.attribute("name")).map(str::to_lowercase).collect();
        for node in nodes {
            let raw = node.attribute("name").context("Missing range name")?;
            // Letters of every alphabet. A name with anything else is left behind like one that points outside
            let odd = raw.is_empty() || raw.encode_utf16().count() > 255 || !raw.chars().all(|c| c.is_alphanumeric() || matches!(c,'_'|'.'|'\\'));
            let scope = node.attribute("localSheetId").map(str::parse::<usize>).transpose()?;
            let id = defs.len();
            ensure!(id < 10000 && self.ranges.ids.insert((scope,raw.to_lowercase()),id).is_none(), "Too many or duplicate defined names");
            let mut name = raw.to_owned();
            if odd { self.ranges.dropped.insert(id); }
            if let Some(i) = scope {
                if i >= self.names.len() { self.ranges.dropped.insert(id); }
            } else {
                let base: String = raw.chars().take(120).collect();
                let mut renamed = false;
                while (renamed && original.contains(&name.to_lowercase())) || !book.globals.insert(name.to_lowercase()) {
                    let suffix = book.suffixes.entry(base.to_lowercase()).or_insert(1);
                    *suffix += 1;
                    renamed = true;
                    name = format!("{base}_{suffix}");
                }
            }
            self.ranges.names.push(name);
            defs.push((node,scope));
        }
        // Resolve forward references before dropping names that depend on a missing sheet.
        let mut users = vec![vec![];defs.len()];
        let mut formulas = vec![];
        for (id,(node,scope)) in defs.iter().enumerate() {
            let mut refs = vec![];
            let f = self.rewrite(&content(*node),*scope,true,&mut refs)?;
            for r in refs { users[r].push(id); }
            if f.is_none() { self.ranges.dropped.insert(id); }
            formulas.push(f);
        }
        let mut pending: Vec<_> = self.ranges.dropped.iter().copied().collect();
        while let Some(id) = pending.pop() {
            for &u in &users[id] { if self.ranges.dropped.insert(u) { pending.push(u); } }
        }
        for (id,(node,scope)) in defs.into_iter().enumerate() {
            if self.ranges.dropped.contains(&id) { self.ranges.omitted.set(true); continue }
            write!(book.defined,r#"<definedName name="{}""#,escape(&self.ranges.names[id]))?;
            if let Some(i) = scope { write!(book.defined,r#" localSheetId="{}""#,book.sheets.len()+i)?; }
            if matches!(node.attribute("hidden"),Some("1"|"true")) { book.defined.push_str(r#" hidden="1""#); }
            write!(book.defined,">{}</definedName>",escape(formulas[id].as_deref().unwrap()))?;
            ensure!(book.defined.len() <= 30 << 20, "Merged workbook too large");
        }
        Ok(())
    }

    // Validate the entire expression even after an unknown sheet. A broken
    // reference must not mask a refused function later in the same formula.
    pub(super) fn rewrite(&self, text: &str, scope: Option<usize>, metadata: bool, refs: &mut Vec<usize>) -> Result<Option<String>> {
        static TOKENS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        static CHECK: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        // Scan separately so a name token cannot swallow e.g. _xlfn.IMAGE.
        let check = CHECK.get_or_init(|| regex::Regex::new(r##""(?:[^"]|"")*"|'(?:[^']|'')*'!|[\[\]|]|(?i:\b(?:WEBSERVICE|DDE|RTD|CALL|EXEC|REGISTER(?:\.ID)?|HYPERLINK|IMAGE|COPILOT|IMPORT(?:DATA|XML|HTML|FEED|RANGE))\s*\(|\b_xleta\.(?:WEBSERVICE|RTD|CALL|HYPERLINK|IMAGE|COPILOT|IMPORT))"##).unwrap());
        let tokens = TOKENS.get_or_init(|| regex::Regex::new(r##""(?:[^"]|"")*"|#(?:REF|VALUE|DIV/0|NUM|NULL|SPILL|CALC)!|'(?:[^']|'')*'!|[\w.]+!|[\w.$\\]+"##).unwrap());
        ensure!(text.len() <= 32768, "Formula too long");
        for m in check.find_iter(text) {
            let s = m.as_str();
            ensure!(s.starts_with('"') || (s.ends_with('!') && !s.contains(['[',']','|'])), "External formulas aren't supported");
        }
        let mut out = String::new();
        let mut at = 0;
        let mut missing = metadata && text.trim().is_empty();
        let mut qualified = None;
        for token in tokens.find_iter(text) {
            let s = token.as_str();
            let target = qualified.take().filter(|(end,_)| *end == token.start()).map_or(scope, |(_,i)| Some(i));
            if s.starts_with(['"','#']) {
                if metadata && s == "#REF!" { missing = true; }
                continue
            }
            if let Some(name) = s.strip_suffix('!') {
                let raw = name.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).unwrap_or(name).replace("''","'");
                let key = raw.to_lowercase();
                let Some(title) = self.names.get(&key) else { missing = true; continue };
                qualified = self.ranges.sheets.get(&key).map(|&i| (token.end(),i));
                if *title == raw { continue }
                out.push_str(&text[at..token.start()]);
                write!(out,"'{}'!",title.replace('\'',"''"))?;
            } else {
                if text[token.end()..].trim_start().starts_with('(') { continue }
                let key = s.to_lowercase();
                let Some(&id) = self.ranges.ids.get(&(target,key.clone())).or_else(|| self.ranges.ids.get(&(None,key))) else {
                    // A bare unresolved name could bind to another workbook after merging.
                    let column = text[..token.start()].ends_with(':') || text[token.end()..].starts_with(':');
                    if metadata && !literal_or_address(s,column) { missing = true; }
                    continue
                };
                refs.push(id);
                out.push_str(&text[at..token.start()]);
                if self.ranges.dropped.contains(&id) {
                    if metadata { missing = true; }
                    out.push_str("#REF!");
                } else { out.push_str(&self.ranges.names[id]); }
            }
            at = token.end();
        }
        out.push_str(&text[at..]);
        ensure!(out.len() <= 32768, "Formula too long");
        Ok((!missing).then_some(out))
    }

    pub(super) fn rules(&self, root: Node, out: &mut String) -> Result<()> {
        for group in root.children().filter(|n| n.has_tag_name("conditionalFormatting")) {
            let mut rules = String::new();
            for rule in group.children().filter(|n| n.has_tag_name("cfRule")) {
                self.rule(rule,&mut rules)?;
            }
            if group.attribute("sqref").is_some_and(|s| s.contains('!')) { self.ranges.omitted.set(true); continue }
            if !rules.is_empty() {
                out.push_str("<conditionalFormatting");
                attributes(out,group,&[])?;
                write!(out,">{rules}</conditionalFormatting>")?;
            }
        }
        for group in root.children().filter(|n| n.has_tag_name("dataValidations")) {
            let mut rules = String::new();
            let mut count = 0;
            for rule in group.children().filter(|n| n.has_tag_name("dataValidation")) {
                if self.rule(rule,&mut rules)? { count += 1; }
            }
            if count > 0 {
                write!(out,r#"<dataValidations count="{count}""#)?;
                attributes(out,group,&["count"])?;
                write!(out,">{rules}</dataValidations>")?;
            }
        }
        Ok(())
    }

    fn rule(&self, node: Node, out: &mut String) -> Result<bool> {
        let start = out.len();
        let mut keep = !node.attribute("sqref").is_some_and(|s| s.contains('!'));
        self.rule_xml(node,out,&mut keep)?;
        if !keep { out.truncate(start); self.ranges.omitted.set(true); }
        Ok(keep)
    }

    fn rule_xml(&self, node: Node, out: &mut String, keep: &mut bool) -> Result<()> {
        let name = node.tag_name().name();
        if name == "extLst" { return Ok(()) }
        write!(out,"<{name}")?;
        let rgb = self.ranges.theme.as_ref().and_then(|t| t.rgb(node));
        if let Some(rgb) = rgb { write!(out,r#" rgb="FF{rgb:06X}""#)?; }
        for a in node.attributes().filter(|a| a.namespace().is_none() && rgb.is_none()) {
            let value = match a.name() {
                "dxfId" => {
                    let id = a.value().parse::<usize>()?;
                    ensure!(id < self.ranges.dxfs.len(), "Unknown conditional format");
                    (self.ranges.dxfs.start+id).to_string()
                }
                // Excel keeps references here for every type, not only for formulas
                "val" if name == "cfvo" && !a.value().bytes().all(|b| b.is_ascii_digit() || matches!(b,b'.'|b'-')) =>
                    self.rule_formula(a.value(),keep)?,
                _ => a.value().to_owned(),
            };
            write!(out,r#" {}="{}""#,a.name(),escape(&value))?;
        }
        out.push('>');
        if matches!(name,"formula"|"formula1"|"formula2"|"f") {
            out.push_str(&escape(&self.rule_formula(&content(node),keep)?));
        } else {
            for child in node.children().filter(Node::is_element) { self.rule_xml(child,out,keep)?; }
        }
        write!(out,"</{name}>")?;
        ensure!(out.len() <= 30 << 20, "Merged workbook too large");
        Ok(())
    }

    fn rule_formula(&self, text: &str, keep: &mut bool) -> Result<String> {
        match self.rewrite(text,self.ranges.sheet,true,&mut vec![])? {
            Some(s) => Ok(s),
            None => { *keep = false; Ok(String::new()) }
        }
    }
}

fn content(node: Node) -> String {
    node.children().filter(Node::is_text).filter_map(|n| n.text()).collect()
}

fn literal_or_address(s: &str, column: bool) -> bool {
    let letters = s.trim_start_matches('$');
    if column && letters.len() <= 3 && letters.bytes().all(|b| b.is_ascii_alphabetic()) { return true }
    static VALUE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    VALUE.get_or_init(|| regex::Regex::new(r"(?i)^(?:true|false|\$?[A-Z]{1,3}\$?[0-9]+|\$?[0-9.]+(?:e[0-9]*)?)$").unwrap()).is_match(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(def: &str, condition: &str, validation: &str) -> Parts {
        let sheets = format!(r#"<worksheet><sheetData><row r="1"><c r="A1"><v>3</v></c><c r="B1"><f>Amount+1</f><v>4</v></c></row></sheetData>
            <conditionalFormatting sqref="A1"><cfRule type="expression" priority="1" dxfId="0"><formula>{condition}</formula></cfRule>
            <cfRule type="expression" priority="2"><formula>Gone!A1</formula></cfRule></conditionalFormatting>
            <dataValidations count="2"><dataValidation type="list" sqref="B2"><formula1>{validation}</formula1></dataValidation>
            <dataValidation type="custom" sqref="C2"><formula1>Broken</formula1></dataValidation></dataValidations></worksheet>"#);
        let mut files = open_workbook("xlsx",&workbook(vec![("Data".to_string(),sheets)]).unwrap()).unwrap();
        files.insert("xl/styles.xml".into(),br#"<styleSheet><dxfs><dxf><font><b/></font></dxf></dxfs></styleSheet>"#.to_vec());
        let xml = String::from_utf8(files["xl/workbook.xml"].clone()).unwrap().replace("</workbook>",&format!(
            r#"<definedNames><definedName name="Amount">{def}</definedName>
            <definedName name="Local" localSheetId="0">Amount</definedName>
            <definedName name="Broken">Outside</definedName><definedName name="Outside">Gone!A1</definedName></definedNames></workbook>"#));
        files.insert("xl/workbook.xml".into(),xml.into_bytes());
        files
    }

    #[test]
    fn names_styles_and_rules_follow_sheets() {
        let files = input("Data!$A$1","Amount&gt;Data!A1","Local");
        let mut book = Book::default();
        for _ in 0..2 { book.add(&files,None,None,"").unwrap(); }
        let bytes = book.finish().unwrap();
        let parts = open_workbook("xlsx",&bytes).unwrap();
        let wb = xml(&parts["xl/workbook.xml"]).unwrap();
        let names: Vec<_> = wb.descendants().filter(|n| n.has_tag_name("definedName"))
            .map(|n|(n.attribute("name").unwrap(),n.attribute("localSheetId"),n.text().unwrap())).collect();
        assert_eq!(names,[("Amount",None,"Data!$A$1"),("Local",Some("0"),"Amount"),
            ("Amount_2",None,"'Data (2)'!$A$1"),("Local",Some("1"),"Amount_2")]);
        let sheet = xml(&parts["xl/worksheets/sheet2.xml"]).unwrap();
        let get = |tag: &str| sheet.descendants().find(|n| n.has_tag_name(tag)).unwrap();
        assert_eq!(get("f").text(),Some("Amount_2+1"));
        assert_eq!(get("cfRule").attribute("dxfId"),Some("1"));
        assert_eq!(get("formula").text(),Some("Amount_2>'Data (2)'!A1"));
        assert_eq!(get("dataValidations").attribute("count"),Some("1"));
        assert_eq!(get("formula1").text(),Some("Local"));
        assert_eq!(sheet.descendants().filter(|n| n.has_tag_name("cfRule")).count(),1);
        let view = preview("xlsx",&bytes,1);
        assert_eq!(view["warning"],OMITTED);
        assert_eq!(view["rows"],serde_json::json!([["3","4"]]));
    }

    #[test]
    fn thresholds_and_many_alike_names() {
        let mut files = input("Data!$A$1","TRUE","1");
        let scale = |val: &str| format!(r#"<conditionalFormatting sqref="A1"><cfRule type="colorScale" priority="3"><colorScale><cfvo type="num" val="{val}"/><cfvo type="max"/></colorScale></cfRule></conditionalFormatting><dataValidations"#);
        let sheet = String::from_utf8(files["xl/worksheets/sheet1.xml"].clone()).unwrap();
        let mut put = |val: &str| { files.insert("xl/worksheets/sheet1.xml".into(),sheet.replacen("<dataValidations",&scale(val),1).into_bytes()); files.clone() };
        let mut book = Book::default();
        for _ in 0..2 { book.add(&put("Amount"),None,None,"").unwrap(); }
        assert!(book.sheets[0].1.contains(r#"val="Amount""#) && book.sheets[1].1.contains(r#"val="Amount_2""#));
        assert!(Book::default().add(&put("[Book.xlsx]S!A1"),None,None,"").is_err());
        assert!(Book::default().add(&put("WEBSERVICE(A1)"),None,None,"").is_err());

        // Ten thousand names that start alike, twice, one of them with a character Papillon leaves behind
        let base = "a".repeat(130);
        let names: String = (0..9995).map(|i| format!(r#"<definedName name="{base}{i}">1</definedName>"#)).chain(["<definedName name=\"Wh?t\">1</definedName>".into()]).collect();
        let mut files = put("1");
        let wb = String::from_utf8(files["xl/workbook.xml"].clone()).unwrap().replace("<definedNames>",&format!("<definedNames>{names}"));
        files.insert("xl/workbook.xml".into(),wb.into_bytes());
        let began = std::time::Instant::now();
        let mut book = Book::default();
        for _ in 0..3 { book.add(&files,None,None,"").unwrap(); }
        assert!(book.omitted && !book.defined.contains("Wh?t") && began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
    }

    #[test]
    fn refused_in_all_formula_locations() {
        for bad in ["Gone!A1+WEBSERVICE(A1)", "_xlfn.IMAGE(A1)", "'[Book.xlsx]Data'!A1", "DDE(A1)", "Table[Col]", "MAP(A1,_xleta.WEBSERVICE)", "EXEC(1)"] {
            for files in [input(bad,"1","2"),input("1",bad,"2"),input("1","2",bad)] {
                let error = Book::default().add(&files,None,None,"").unwrap_err();
                assert!(error.to_string().contains("External formulas"),"{bad}: {error}");
            }
        }
    }
}
