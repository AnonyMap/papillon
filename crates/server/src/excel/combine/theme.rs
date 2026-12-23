//! A workbook can have only one theme. Resolve other workbooks' style
//! references against their own colors and Latin typefaces before combining.
use super::*;

pub(super) struct Theme {
    colors: [u32;12],
    fonts: [String;2],
}

impl Default for Theme {
    fn default() -> Self {
        // Office defaults in SpreadsheetML index order (light before dark).
        Self { colors: [0xffffff,0x000000,0xeeece1,0x1f497d,0x4f81bd,0xc0504d,
            0x9bbb59,0x8064a2,0x4bacc6,0xf79646,0x0000ff,0x800080],
            fonts: ["Cambria".into(),"Calibri".into()] }
    }
}

impl Theme {
    /// The theme's XML, or nothing for one with pictures or links, which can't come along. Its colors and
    /// fonts still count: the last value says the workbook's styles need them written out.
    pub(super) fn read(files: &Parts) -> Result<(Option<&str>,Self,bool)> {
        let rels = xml(files.get("xl/_rels/workbook.xml.rels").context("Missing workbook relationships")?)?;
        let link = rels.root_element().children().find(|n| n.has_tag_name("Relationship")
            && n.attribute("Type").is_some_and(|s| s.ends_with("/theme")));
        let bytes = if let Some(link) = link {
            ensure!(link.attribute("TargetMode").unwrap_or("Internal") == "Internal", "External theme");
            let path = link.attribute("Target").context("Missing theme path")?;
            let path = path.strip_prefix('/').map_or_else(|| format!("xl/{path}"),str::to_string);
            files.get(&path).context("Missing theme")?
        } else if let Some(bytes) = files.get("xl/theme/theme1.xml") {
            bytes
        } else {
            return Ok((None,Self::default(),false))
        };
        let doc = xml(bytes)?;
        let root = doc.root_element();
        // Only the XML travels. Never carry a link or a processing instruction.
        ensure!(root.has_tag_name("theme"), "Invalid theme");
        let linked = doc.descendants().any(|n| n.is_pi() ||
            n.attributes().any(|a| a.namespace().is_some_and(|ns| ns.ends_with("/relationships"))));
        let elements = root.children().find(|n| n.has_tag_name("themeElements")).context("Missing theme elements")?;
        let scheme = elements.children().find(|n| n.has_tag_name("clrScheme")).context("Missing theme colors")?;
        let mut theme = Self::default();
        for (i,slot) in ["lt1","dk1","lt2","dk2","accent1","accent2","accent3","accent4",
            "accent5","accent6","hlink","folHlink"].iter().enumerate() {
            let color = scheme.children().find(|n| n.has_tag_name(*slot))
                .and_then(|n| n.children().find(Node::is_element)).context("Missing theme color")?;
            let hex = match color.tag_name().name() {
                "srgbClr" => color.attribute("val"),
                "sysClr" => color.attribute("lastClr"),
                _ => None,
            }.filter(|s| s.len()==6 && s.bytes().all(|b| b.is_ascii_hexdigit())).context("Invalid theme color")?;
            theme.colors[i] = u32::from_str_radix(hex,16)?;
        }
        if let Some(fonts) = elements.children().find(|n| n.has_tag_name("fontScheme")) {
            for (i,tag) in ["majorFont","minorFont"].iter().enumerate() {
                if let Some(face) = fonts.children().find(|n| n.has_tag_name(*tag))
                    .and_then(|n| n.children().find(|n| n.has_tag_name("latin")))
                    .and_then(|n| n.attribute("typeface")).filter(|s| !s.is_empty()) {
                    ensure!(face.encode_utf16().count() <= 64, "Invalid theme font");
                    theme.fonts[i] = face.to_owned();
                }
            }
        }
        Ok((if linked { None } else { Some(std::str::from_utf8(bytes)?) },theme,linked))
    }

    pub(super) fn face(&self, font: Node) -> Option<&str> {
        let scheme = font.children().find(|n| n.has_tag_name("scheme"))?;
        match scheme.attribute("val")? {
            "major" => Some(&self.fonts[0]),
            "minor" => Some(&self.fonts[1]),
            _ => None,
        }
    }

    pub(super) fn rgb(&self, node: Node) -> Option<u32> {
        if !matches!(node.tag_name().name(),"color"|"fgColor"|"bgColor") { return None }
        let index = node.attribute("theme")?.parse::<usize>().ok()?;
        let color = *self.colors.get(index)?;
        let tint = node.attribute("tint").and_then(|s| s.parse::<f64>().ok())
            .filter(|v| (-1.0..=1.0).contains(v)).unwrap_or(0.);
        Some(tinted(color,tint))
    }
}

fn tinted(rgb: u32, tint: f64) -> u32 {
    if tint == 0. { return rgb }
    // Change HSL lightness, preserving hue and saturation by scaling the
    // distance of each channel from the midpoint of the lightest and darkest.
    let [_,r,g,b] = rgb.to_be_bytes();
    let light = (f64::from(r.max(g).max(b)) + f64::from(r.min(g).min(b))) / 2.;
    let next = if tint < 0. { light*(1.+tint) } else { light+(255.-light)*tint };
    let scale = if light == 0. || light == 255. { 0. } else { next.min(255.-next)/light.min(255.-light) };
    let channel = |v| (next + (f64::from(v)-light)*scale).round() as u8;
    u32::from_be_bytes([0,channel(r),channel(g),channel(b)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Parts {
        let sheet = r#"<worksheet><sheetData><row><c><v>1</v></c></row></sheetData>
            <conditionalFormatting sqref="A1"><cfRule type="dataBar" priority="1"><dataBar>
            <cfvo type="min"/><cfvo type="max"/><color theme="1"/></dataBar></cfRule></conditionalFormatting></worksheet>"#;
        let mut files = open_workbook("xlsx",&workbook(vec![("Data".into(),sheet.into())]).unwrap()).unwrap();
        files.insert("xl/styles.xml".into(),br#"<styleSheet><fonts><font><name val="Old"/><scheme val="major"/></font></fonts>
            <fills><fill><patternFill><fgColor theme="4" tint="0.5"/><bgColor theme="0"/></patternFill></fill></fills>
            <borders><border><left><color theme="11"/></left><right><color rgb="FF123456"/></right></border></borders>
            <cellXfs><xf fontId="0" fillId="0" borderId="0"/></cellXfs>
            <dxfs><dxf><font><color theme="4"/></font></dxf></dxfs></styleSheet>"#.to_vec());
        files
    }

    fn themed() -> Parts {
        let mut files = input();
        let part = r#"<theme><themeElements><clrScheme>
            <dk1><sysClr val="windowText" lastClr="112233"/></dk1><lt1><srgbClr val="FFEEEE"/></lt1>
            <dk2><srgbClr val="222222"/></dk2><lt2><srgbClr val="EEEEEE"/></lt2>
            <accent1><srgbClr val="800000"/></accent1><accent2><srgbClr val="222222"/></accent2>
            <accent3><srgbClr val="333333"/></accent3><accent4><srgbClr val="444444"/></accent4>
            <accent5><srgbClr val="555555"/></accent5><accent6><srgbClr val="666666"/></accent6>
            <hlink><srgbClr val="AAAAAA"/></hlink><folHlink><srgbClr val="ABCDEF"/></folHlink>
            </clrScheme><fontScheme><majorFont><latin typeface="A &amp; B"/></majorFont></fontScheme></themeElements></theme>"#;
        files.insert("xl/theme/theme1.xml".into(),part.as_bytes().to_vec());
        files
    }

    fn merge(inputs: &[&Parts]) -> Vec<u8> {
        let mut book = Book::default();
        for files in inputs { book.add(files,None,None,"").unwrap(); }
        book.finish().unwrap()
    }

    #[test]
    fn matching_themes_stay_live() {
        let mut files = themed();
        let part = files.remove("xl/theme/theme1.xml").unwrap();
        files.insert("xl/theme/other.xml".into(),part.clone());
        let rels = files.get_mut("xl/_rels/workbook.xml.rels").unwrap();
        *rels = String::from_utf8_lossy(rels).replace("</Relationships>",
            r#"<Relationship Id="t" Type="urn:test/theme" Target="/xl/theme/other.xml"/></Relationships>"#).into_bytes();
        let out = open_workbook("xlsx",&merge(&[&files,&themed()])).unwrap();
        assert_eq!(out["xl/theme/theme1.xml"],part);
        let rels = xml(&out["xl/_rels/workbook.xml.rels"]).unwrap();
        assert_eq!(rels.descendants().filter(|n| n.attribute("Target")==Some("theme/theme1.xml")
            && n.attribute("Type").is_some_and(|v| v.ends_with("/theme"))).count(),1);
        let types = xml(&out["[Content_Types].xml"]).unwrap();
        assert!(types.descendants().any(|n| n.attribute("PartName")==Some("/xl/theme/theme1.xml")
            && n.attribute("ContentType")==Some("application/vnd.openxmlformats-officedocument.theme+xml")));
        let styles = xml(&out["xl/styles.xml"]).unwrap();
        assert_eq!(styles.descendants().filter(|n| n.attribute("tint")==Some("0.5")).count(),2);
        assert_eq!(styles.descendants().filter(|n| n.has_tag_name("scheme")).count(),2);
    }

    #[test]
    fn later_theme_after_plain_workbook() {
        let bytes = merge(&[&input(),&themed()]);
        let out = open_workbook("xlsx",&bytes).unwrap();
        assert!(!out.contains_key("xl/theme/theme1.xml"));
        assert!(preview("xlsx",&bytes,1).get("warning").is_none());
        let styles = xml(&out["xl/styles.xml"]).unwrap();
        let colors: Vec<_> = styles.descendants().filter_map(|n| n.attribute("rgb")).collect();
        // Halfway from dark red to white in HSL has lightness 159.5.
        assert_eq!(colors,["FFFF4040","FFFFEEEE","FF123456","FFABCDEF","FF123456","FF800000"]);
        assert!(styles.descendants().any(|n| n.has_tag_name("name") && n.attribute("val")==Some("A & B")));
        let sheet = xml(&out["xl/worksheets/sheet2.xml"]).unwrap();
        assert!(sheet.descendants().any(|n| n.attribute("rgb")==Some("FF112233")));
    }

    #[test]
    fn broken_theme_defaults_without_bypassing_checks() {
        let mut bad = input();
        bad.insert("xl/theme/theme1.xml".into(),b"<theme>".to_vec());
        let first = merge(&[&bad,&themed()]);
        assert_eq!(preview("xlsx",&first,0)["warning"],DEFAULT_THEME);
        assert!(!open_workbook("xlsx",&first).unwrap().contains_key("xl/theme/theme1.xml"));
        let second = merge(&[&themed(),&bad]);
        assert_eq!(preview("xlsx",&second,1)["warning"],DEFAULT_THEME);
        let out = open_workbook("xlsx",&second).unwrap();
        let styles = xml(&out["xl/styles.xml"]).unwrap();
        assert!(styles.descendants().any(|n| n.attribute("rgb")==Some("FF4F81BD")));
        bad.insert("xl/worksheets/sheet1.xml".into(),b"<worksheet><sheetData><row><c><f>[Other.xlsx]X!A1</f></c></row></sheetData></worksheet>".to_vec());
        assert!(Book::default().add(&bad,None,None,"").unwrap_err().to_string().contains("External"));
    }

    #[test]
    fn external_theme_links_never_travel() {
        let mut files = themed();
        let rels = files.get_mut("xl/_rels/workbook.xml.rels").unwrap();
        *rels = String::from_utf8_lossy(rels).replace("</Relationships>",
            r#"<Relationship Id="t" Type="urn:test/theme" TargetMode="External" Target="https://example.invalid/theme.xml"/></Relationships>"#).into_bytes();
        let mut linked = themed();
        let part = linked.get_mut("xl/theme/theme1.xml").unwrap();
        *part = String::from_utf8_lossy(part).replace("</theme>",
            r#"<blip xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:link="rId1"/></theme>"#).into_bytes();
        for (input,usable) in [(files,false),(linked,true)] {
            let bytes = merge(&[&input]);
            let out = open_workbook("xlsx",&bytes).unwrap();
            assert_eq!(preview("xlsx",&bytes,0).get("warning").is_none(),usable);
            let styles = xml(&out["xl/styles.xml"]).unwrap();
            assert_eq!(styles.descendants().any(|n| n.attribute("rgb")==Some("FFABCDEF")),usable);
            assert!(!out.contains_key("xl/theme/theme1.xml"));
            assert!(!String::from_utf8_lossy(&out["xl/_rels/workbook.xml.rels"]).contains("theme"));
        }
    }

    #[test]
    fn retained_theme_counts_toward_merge_limit() {
        let mut files = themed();
        files.remove("xl/styles.xml");
        let mut book = Book { size: (30 << 20)-files["xl/theme/theme1.xml"].len()+1, ..Book::default() };
        assert_eq!(book.add(&files,None,None,"").unwrap_err().to_string(),"Merged workbook too large");
        assert!(book.sheets.is_empty());
    }

    #[test]
    fn tint_extremes_and_neutrals() {
        assert_eq!(tinted(0xabcdef,-1.),0);
        assert_eq!(tinted(0x123456,1.),0xffffff);
        assert_eq!(tinted(0xffffff,-0.5),0x808080);
        assert_eq!(tinted(0,0.5),0x808080);
        assert_eq!(tinted(0x808080,-0.5),0x404040);
        assert_eq!(tinted(0xff8080,-0.5),0xc00000);
    }
}
