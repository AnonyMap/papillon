//! Helpers for reading XML and replacing parts of it in place.
use anyhow::{anyhow, Result};
use roxmltree::{Document, Node};

pub fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\r', "&#13;") }
pub fn esc_attr(s: &str) -> String { esc(s).replace('"', "&quot;").replace('\'', "&apos;").replace('\n', "&#10;").replace('\t', "&#9;") }
#[test]
fn attribute_values_round_trip_in_both_quote_styles() {
    let value = "O'Brien & \"Co\"\nEast\tWest\r";
    for quote in ['\'', '"'] {
        let xml = format!("<site name={quote}{}{quote}/>", esc_attr(value));
        assert_eq!(doc(&xml).unwrap().root_element().attribute("name"), Some(value));
    }
}
/// The parser calls itself for every nested element, so a small file nested thousands deep would use up the
/// stack and end the whole process. It also compares each attribute with all the others on its element, so one tag
/// with a great many would keep it busy for minutes. And it copies every namespace in scope for each element that
/// declares one more, so a small file could fill the memory. Run this before parsing anything that came from outside.
pub fn check_depth(s: &str, max: usize) -> Result<()> {
    let b = s.as_bytes();
    let (mut i, mut depth) = (0, 0usize);
    // Namespaces declared by each open element and those around it, and about how often the parser compares two in all:
    // it looks up every prefix from the start, and an element that declares one checks each inherited name again
    let (mut scopes, mut work) = (vec![0usize], 0usize);
    let after = |from: usize, end: &str| s.as_bytes()[from..].windows(end.len()).position(|w| w == end.as_bytes()).map(|n| from + n + end.len());
    while let Some(n) = b[i..].iter().position(|c| *c == b'<') {
        i += n;
        let rest = &b[i..];
        let skip = if rest.starts_with(b"<!--") { after(i + 4, "-->") }
            else if rest.starts_with(b"<![CDATA[") { after(i + 9, "]]>") }
            else if rest.starts_with(b"<?") { after(i + 2, "?>") }
            else if rest.starts_with(b"</") { depth = depth.saturating_sub(1); scopes.truncate(depth + 1); after(i + 2, ">") }
            else if rest.starts_with(b"<!") { None }
            else {
                // To the end of the tag: a quoted value may hold a >
                let (mut quote, mut attributes) = (0, 0usize);
                let end = rest.iter().position(|c| {
                    if quote != 0 { if *c == quote { quote = 0 } } else if matches!(c, b'"' | b'\'') { quote = *c; attributes += 1 }
                    *c == b'>' && quote == 0
                });
                if attributes > 1000 { return Err(anyhow!("An XML element may have at most 1,000 attributes")) }
                let own = rest[..end.unwrap_or(0)].windows(6).filter(|w| w[0].is_ascii_whitespace() && &w[1..] == b"xmlns").count();
                let scope = scopes.last().unwrap_or(&0) + own;
                work += scope * (1 + attributes + if own > 0 { scope } else { 0 });
                if scope > 1000 || work > 200_000_000 { return Err(anyhow!("This XML declares too many namespaces")) }
                if end.is_none_or(|e| rest[e - 1] != b'/') {
                    depth += 1;
                    scopes.push(scope);
                    if depth > max { return Err(anyhow!("XML elements may nest at most {max} levels deep")) }
                }
                end.map(|e| i + e + 1)
            };
        // Cut off, or a document type, which the parser refuses with its position
        let Some(next) = skip else { break };
        i = next;
    }
    Ok(())
}
pub fn doc(s: &str) -> Result<Document<'_>> {
    check_depth(s, 128)?;
    let options = roxmltree::ParsingOptions { nodes_limit: 250_000, ..Default::default() };
    let d = Document::parse_with_options(s, options).map_err(|e| match e {
        roxmltree::Error::NodesLimitReached => anyhow!("XML exceeds 250,000 nodes; split this object"),
        _ => anyhow!("This file isn't valid XML at {}", e.pos()),
    })?;
    Ok(d)
}
#[test]
fn xml_attribute_budget() {
    let tag = |n: usize| format!("<a {}/>", (0..n).map(|i| format!("a{i}='>'")).collect::<Vec<_>>().join(" "));
    assert!(doc(&tag(1000)).is_ok());
    assert!(doc(&tag(1001)).is_err_and(|e| e.to_string().contains("attributes")));
}
#[test]
fn xml_namespace_budget() {
    let names = |from: usize, n: usize| (from..from + n).map(|i| format!(" xmlns:a{i}='u'")).collect::<String>();
    // Each level adds to the ones around it, and siblings don't
    let nested = |levels: usize| format!("{}{}", (0..levels).map(|l| format!("<x{}>", names(l * 100, 100))).collect::<String>(), "</x>".repeat(levels));
    assert!(doc(&nested(10)).is_ok());
    assert!(doc(&nested(11)).is_err_and(|e| e.to_string().contains("namespaces")));
    assert!(doc(&format!("<x>{}</x>", nested(9).repeat(20))).is_ok());
    let copied = |n: usize| format!("<x{}>{}</x>", names(0, 900), "<a xmlns:b='u'/>".repeat(n));
    assert!(doc(&copied(100)).is_ok());
    assert!(doc(&copied(1000)).is_err_and(|e| e.to_string().contains("namespaces")));
    let prefixed = |n: usize| format!("<x{}>{}</x>", names(0, 900), "<a a899:b='1' a898:c='2'/>".repeat(n));
    assert!(doc(&prefixed(100)).is_ok());
    assert!(doc(&prefixed(100_000)).is_err_and(|e| e.to_string().contains("namespaces")));
    // Exports often repeat a few on every element
    assert!(doc(&format!("<x{}>{}</x>", names(0, 30), "<a xmlns:b='u' xmlns:c='v'>1</a>".repeat(100_000))).is_ok());
}
#[test]
fn xml_node_budget() {
    let text = format!("<items>{}</items>", "<item/>".repeat(250_000));
    assert!(doc(&text).is_err_and(|e| e.to_string().contains("250,000")));
}
#[test]
fn xml_depth_boundary() {
    let nested = |n| format!("{}{}", "<x>".repeat(n), "</x>".repeat(n));
    assert!(doc(&nested(128)).is_ok());
    assert!(doc(&nested(129)).is_err_and(|e| e.to_string().contains("128 levels")));
    // Parsing comes before the depth check, so it mustn't run out of stack on the way there
    let deep = nested(120_000);
    let small = std::thread::Builder::new().stack_size(1 << 20).spawn(move || doc(&deep).is_err()).unwrap();
    assert!(small.join().unwrap());
    // Only elements that stay open count
    let flat = "<a b='>'/><!-- <x> --><![CDATA[<x>]]><?p <x>?><c d=\"/>\">1</c >".repeat(200);
    assert!(doc(&format!("<x>{flat}</x>")).is_ok());
    for hidden in ["<a b='/>'>", "<a b=\"'\" c='/'>", "<!----><a>", "<a\n>"] {
        let name = format!("{}{}", hidden.repeat(129), "</a>".repeat(129));
        assert!(doc(&name).is_err_and(|e| e.to_string().contains("128 levels")), "{hidden}");
    }
}
#[test]
fn malformed_xml_reports_position() {
    let message = doc("<site>\n</sites>").unwrap_err().to_string();
    assert!(message.contains("2:"), "{message}");
}
pub trait NodeX<'a, 'i> {
    fn child(&self, name: &str) -> Option<Node<'a, 'i>>;
    fn kids(&self, name: &'static str) -> Vec<Node<'a, 'i>>;
    fn txt(&self, name: &str) -> String;
    fn all_text(&self) -> String;
    fn attr(&self, name: &str) -> Option<String>;
    fn path(&self, names: &[&str]) -> Option<Node<'a, 'i>>;
}
impl<'a, 'i> NodeX<'a, 'i> for Node<'a, 'i> {
    fn child(&self, name: &str) -> Option<Node<'a, 'i>> { self.children().find(|c| c.is_element() && c.tag_name().name() == name) }
    fn kids(&self, name: &'static str) -> Vec<Node<'a, 'i>> { self.children().filter(|c| c.is_element() && c.tag_name().name() == name).collect() }
    fn txt(&self, name: &str) -> String { self.child(name).map(|c| c.all_text()).unwrap_or_default() }
    fn all_text(&self) -> String { self.children().filter(|c| c.is_text()).filter_map(|c| c.text()).collect() }
    /// Attribute by local name, whatever its namespace.
    fn attr(&self, name: &str) -> Option<String> { self.attributes().find(|a| a.name() == name).map(|a| a.value().to_string()) }
    fn path(&self, names: &[&str]) -> Option<Node<'a, 'i>> { names.iter().try_fold(*self, |n, k| n.child(k)) }
}

/// Edits gathered against one source text, applied together.
pub struct Edits<'s> { src: &'s str, list: Vec<(usize, usize, String)> }
impl<'s> Edits<'s> {
    pub fn new(src: &'s str) -> Self { Self { src, list: vec![] } }
    pub fn replace(&mut self, n: Node, with: String) { let r = n.range(); self.list.push((r.start, r.end, with)) }
    /// Replaces an element's content, keeping its tag and attributes.
    pub fn content(&mut self, n: Node, xml: String) {
        let r = n.range();
        let s = &self.src[r.clone()];
        let open = tag_end(s);
        if s[..open].ends_with("/>") {
            let name: String = s[1..].chars().take_while(|c| !c.is_whitespace() && !matches!(c, '/' | '>')).collect();
            self.list.push((r.start + open - 2, r.end, format!(">{xml}</{name}>")));
        } else {
            let close = s.rfind("</").unwrap_or(s.len());
            self.list.push((r.start + open, r.start + close, xml));
        }
    }
    pub fn text(&mut self, n: Node, t: &str) { if n.all_text() != t { self.content(n, esc(t)) } }
    /// Replace just the member slots. Unknown siblings, comments and separators stay put.
    pub fn members(&mut self, parent: Node, old: &[Node], items: Vec<String>, indent: &str) {
        let mut next = items.into_iter();
        for &n in old {
            let item = next.next().unwrap_or_default();
            if self.src[n.range()] != item { self.replace(n, item) }
        }
        let more = next.collect::<Vec<_>>().join(indent);
        if !more.is_empty() {
            if let Some(last) = old.last().copied().or_else(|| parent.last_child()) {
                self.insert(last.range().end, format!("{indent}{more}"));
            } else { self.content(parent, more) }
        }
    }
    pub fn insert(&mut self, at: usize, xml: String) { self.list.push((at, at, xml)) }
    /// The edited text of one range only.
    pub fn slice(mut self, start: usize, end: usize) -> String {
        self.list.sort_by_key(|e| (e.0, e.1));
        let (mut out, mut at) = (String::new(), start);
        for (s, e, t) in self.list { if s < at || e > end { continue } out.push_str(&self.src[at..s]); out.push_str(&t); at = e }
        out + &self.src[at..end]
    }
    pub fn done(mut self) -> String {
        self.list.sort_by_key(|e| (e.0, e.1));
        let mut out = String::with_capacity(self.src.len());
        let mut at = 0;
        for (s, e, t) in self.list { if s < at { continue } out.push_str(&self.src[at..s]); out.push_str(&t); at = e }
        out.push_str(&self.src[at..]);
        out
    }
}
/// End of the opening tag, ignoring any > inside attribute values.
fn tag_end(s: &str) -> usize {
    let mut q = None;
    for (i, c) in s.char_indices() {
        match (q, c) { (Some(x), c) if c == x => q = None, (None, '"' | '\'') => q = Some(c), (None, '>') => return i + 1, _ => {} }
    }
    s.len()
}
impl Edits<'_> { pub fn replace_range(&mut self, s: usize, e: usize, t: String) { self.list.push((s, e, t)) } }
