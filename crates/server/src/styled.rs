//! Cleans the HTML a styled text editor sends. Text people type is shown to others and can end up in email,
//! so only plain formatting gets through. The result is written afresh from what was understood, never copied.

const TAGS: &[&str] = &["p", "div", "br", "b", "strong", "i", "em", "u", "s", "strike", "del", "sub", "sup", "span", "a", "ul", "ol", "li", "table", "thead", "tbody", "tr", "th", "td", "h1", "h2", "h3", "h4", "h5", "h6", "blockquote", "pre", "code"];
/// Their text isn't meant to be read either.
const DROPPED: &[&str] = &["script", "style", "title", "template", "iframe", "noscript", "textarea", "select", "svg", "math", "object"];
const STYLES: &[&str] = &["text-align", "color", "background-color", "font-weight", "font-style", "text-decoration"];

fn entity(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).map_or(rest.len(), |n| n + 1);
        let name = &rest[1..end];
        let known = match name {
            "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''), "nbsp" => Some('\u{a0}'), "colon" => Some(':'), "Tab" => Some('\t'), "NewLine" => Some('\n'),
            n => n.strip_prefix('#').and_then(|d| d.strip_prefix(['x', 'X']).map_or_else(|| d.parse().ok(), |h| u32::from_str_radix(h, 16).ok())).and_then(char::from_u32),
        };
        match known {
            Some(c) => { out.push(c); rest = &rest[end..]; rest = rest.strip_prefix(';').unwrap_or(rest); }
            None => { out.push('&'); rest = &rest[1..]; }
        }
    }
    out + rest
}
fn escape(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\u{a0}', "&nbsp;") }

/// A web, mail or phone address. Browsers skip control characters and spaces in the scheme, so none are allowed.
fn address(u: &str) -> bool {
    let u = u.trim().to_ascii_lowercase();
    !u.chars().any(|c| c.is_control() || c.is_whitespace()) && ["http://", "https://", "mailto:", "tel:"].iter().any(|s| u.starts_with(s))
}
fn style(s: &str) -> String {
    s.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim()))
        .filter(|(k, v)| STYLES.contains(&k.as_str()) && !v.is_empty() && v.len() <= 40 && v.chars().all(|c| c.is_ascii_alphanumeric() || "#(),.% -".contains(c)) && !v.to_ascii_lowercase().contains("url") && !v.to_ascii_lowercase().contains("expression"))
        .map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("; ")
}
/// Splits a tag's inside into attributes. Returns them and where the tag ends, after its `>`.
fn attributes(s: &str) -> Option<(Vec<(String, String)>, usize)> {
    let b = s.as_bytes();
    let (mut i, mut out) = (0, vec![]);
    loop {
        while b.get(i).is_some_and(|c| c.is_ascii_whitespace() || *c == b'/') { i += 1 }
        match b.get(i) { None => return None, Some(b'>') => return Some((out, i + 1)), _ => () }
        let from = i;
        i += 1;
        while b.get(i).is_some_and(|c| !c.is_ascii_whitespace() && !matches!(c, b'=' | b'>' | b'/')) { i += 1 }
        let name = s.get(from..i)?.to_ascii_lowercase();
        while b.get(i).is_some_and(u8::is_ascii_whitespace) { i += 1 }
        let mut value = "";
        if b.get(i) == Some(&b'=') {
            i += 1;
            while b.get(i).is_some_and(u8::is_ascii_whitespace) { i += 1 }
            if let Some(q @ (b'"' | b'\'')) = b.get(i) {
                let end = i + 1 + s[i + 1..].find(*q as char)?;
                value = &s[i + 1..end];
                i = end + 1;
            } else {
                let from = i;
                while b.get(i).is_some_and(|c| !c.is_ascii_whitespace() && *c != b'>') { i += 1 }
                value = s.get(from..i)?;
            }
        }
        out.push((name, entity(value)));
    }
}

pub fn clean(html: &str) -> String {
    let (mut out, mut open, mut rest) = (String::new(), Vec::<&str>::new(), html);
    while let Some(i) = rest.find('<') {
        out.push_str(&escape(&entity(&rest[..i])));
        rest = &rest[i..];
        if let Some(r) = rest.strip_prefix("<!--") { rest = r.find("-->").map_or("", |n| &r[n + 3..]); continue }
        if rest.starts_with("<!") || rest.starts_with("<?") { rest = rest.find('>').map_or("", |n| &rest[n + 1..]); continue }
        let closing = rest.starts_with("</");
        let after = &rest[if closing { 2 } else { 1 }..];
        let n = after.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(after.len());
        let name = after[..n].to_ascii_lowercase();
        // A lone < is text, like the one in "a < b"
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) { out.push_str("&lt;"); rest = &rest[1..]; continue }
        let Some((given, end)) = attributes(&after[n..]) else { rest = ""; continue };
        rest = &after[n + end..];
        if DROPPED.contains(&name.as_str()) {
            if !closing {
                // Looks no further than the closing tag, so many small ones don't each read the whole text
                rest = rest.as_bytes().windows(n + 2).position(|w| w.starts_with(b"</") && w[2..].eq_ignore_ascii_case(name.as_bytes())).map_or("", |n| &rest[n..]);
            }
            continue
        }
        let Some(tag) = TAGS.iter().copied().find(|t| *t == name) else { continue };
        if closing {
            // Close what was opened inside it too, so the text around this field keeps its own look
            if let Some(at) = open.iter().rposition(|t| *t == tag) { while open.len() > at { out.push_str(&format!("</{}>", open.pop().unwrap())) } }
            continue
        }
        if open.len() >= 100 { continue }
        out.push_str(&format!("<{tag}"));
        for (k, v) in &given {
            match k.as_str() {
                "href" if tag == "a" && address(v) => out.push_str(&format!(" href=\"{}\"", escape(v.trim()))),
                "style" => { let s = style(v); if !s.is_empty() { out.push_str(&format!(" style=\"{}\"", escape(&s))) } }
                "colspan" | "rowspan" if matches!(tag, "td" | "th") && v.parse::<u8>().is_ok_and(|n| n > 1) => out.push_str(&format!(" {k}=\"{v}\"")),
                _ => (),
            }
        }
        out.push('>');
        if tag != "br" { open.push(tag) }
    }
    out.push_str(&escape(&entity(rest)));
    while let Some(tag) = open.pop() { out.push_str(&format!("</{tag}>")) }
    out
}

/// What someone would read, to tell an empty editor from one with text.
pub fn blank(html: &str) -> bool {
    let mut inside = false;
    !entity(&html.chars().filter(|c| { let show = !inside && *c != '<'; if *c == '<' { inside = true } else if *c == '>' { inside = false } show }).collect::<String>()).chars().any(|c| !c.is_whitespace())
}

#[test]
fn many_dropped_tags_stay_quick() {
    let start = std::time::Instant::now();
    assert_eq!(clean(&"<svg></SVG>".repeat(200_000)), "");
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

#[test]
fn only_formatting_survives() {
    for (given, want) in [
        ("<p>Hello <b>you</b></p>", "<p>Hello <b>you</b></p>"),
        ("1 < 2 & 3 &lt; 4", "1 &lt; 2 &amp; 3 &lt; 4"),
        ("<p onclick=alert(1) style='color: red; position: fixed'>x</p>", "<p style=\"color: red\">x</p>"),
        ("<script>alert(1)</script>ok", "ok"),
        ("<SCRIPT>alert(1)", ""),
        ("<img src=x onerror=alert(1)>text", "text"),
        ("<a href=\"javascript:alert(1)\">a</a>", "<a>a</a>"),
        ("<a href=\"java&#115;cript&colon;alert(1)\">a</a>", "<a>a</a>"),
        ("<a href='https://example.org/?a=1&amp;b=\"2'>a</a>", "<a href=\"https://example.org/?a=1&amp;b=&quot;2\">a</a>"),
        ("<svg><p title='</svg><img src=x onerror=alert(1)>'>", "'&gt;"),
        ("<b><i>open", "<b><i>open</i></b>"),
        ("</div></p>after", "after"),
        ("<!-- <p>x --> y", " y"),
        ("<p style=\"background-color: url(x); text-align: center\">c</p>", "<p style=\"text-align: center\">c</p>"),
        ("&lt;script&gt;alert(1)&lt;/script&gt;", "&lt;script&gt;alert(1)&lt;/script&gt;"),
        ("<b title=\"unfinished", ""),
        ("caf\u{e9} <u>\u{1f600}</u>", "caf\u{e9} <u>\u{1f600}</u>"),
    ] {
        let got = clean(given);
        assert_eq!(got, want, "{given}");
        assert_eq!(clean(&got), got, "cleaning twice changes nothing: {given}");
    }
    assert!(blank("<p><br></p>&nbsp;") && !blank("<p>a</p>") && !blank("a &lt; b"));
    assert!(clean(&"<b>".repeat(5000)).len() < 1000);
}
