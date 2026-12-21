//! Workbench edits followed by a package export and reimport.
use papillon_package::{edit, parse_object, read, write, Object};
use serde_json::json;

fn exported(o: &Object, xml: String) -> Object {
    let zip = write(&[(o.path.clone(), xml.clone())], &Default::default()).unwrap();
    let saved = read(&zip).unwrap().objects.pop().unwrap();
    assert_eq!(saved.xml, xml);
    saved
}

#[test]
fn field_settings_follow_a_renamed_and_moved_field() {
    let xml = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xsd="urn:other" targetNamespace="urn:bins">
      <xs:complexType name="Bin"><xs:sequence>
        <xs:element name="count" type="xs:int" xsd:unit="kg" minOccurs="0"><xs:annotation>
          <xs:appinfo source="appian.jpa">@Id @GeneratedValue(strategy=AUTO, generator="x)y") @Column(name="qty", precision=9) @Custom</xs:appinfo>
          <xs:appinfo source="other"><xsd:badge/></xs:appinfo>
        </xs:annotation></xs:element>
        <!--separator--><xs:element name="code" type="xs:string" custom="B"/>
      </xs:sequence></xs:complexType></xs:schema>"#;
    let o = parse_object("datatype/bin.xsd", xml).unwrap();
    let fields = json!([{"name":"code","type":"Text","key":true},
        {"originalName":"count","name":"weights","type":"Decimal","list":true},
        {"originalName":null,"name":"count","type":"Integer"}]);
    let out = exported(&o, edit::datatype(&o, "", &fields).unwrap());
    let f = &out.data["fields"];
    assert_eq!(f[0]["key"], true);
    assert_eq!(f[1], json!({"name":"weights","type":"{http://www.w3.org/2001/XMLSchema}double","list":true,"column":"qty","key":false,"generated":false}));
    assert_eq!(f[2]["column"], json!(null));
    for kept in [r#"xsd:unit="kg""#, "<xsd:badge/>", "precision=9", "@Custom", "<!--separator-->", "custom=\"B\""] {
        assert_eq!(out.xml.matches(kept).count(), 1, "{}", out.xml);
    }
    assert!(!out.xml.contains("strategy=AUTO") && !out.xml.contains("y\")"));
    assert!(edit::datatype(&o, "", &json!([fields[0],fields[0]])).is_err());
}

#[test]
fn key_and_column_changes_keep_other_jpa_settings() {
    let xml = r#"<schema xmlns:x="http://www.w3.org/2001/XMLSchema" xmlns:n0="urn:vendor" targetNamespace="urn:bins">
      <complexType name="Bin"><sequence>
        <element name="id" type="x:int"><annotation><appinfo source="appian.jpa"> <![CDATA[@Column(name="old", unique=true)]]><!--keep--></appinfo></annotation></element>
        <element name="part" type="x:int" n0:hint="count"/>
      </sequence></complexType></schema>"#;
    let o = parse_object("datatype/bin.xsd", xml).unwrap();
    let fields = json!([{"name":"id","type":"Integer","key":true,"column":"bin_id"},
        {"name":"part","type":"{urn:parts}Piece"}]);
    let out = exported(&o, edit::datatype(&o, "", &fields).unwrap());
    let f = &out.data["fields"];
    assert_eq!(f[0]["generated"], true);
    assert_eq!(f[0]["column"], "bin_id");
    assert_eq!(f[1]["type"], "{urn:parts}Piece");
    assert!(out.xml.contains("unique=true)") && out.xml.contains("<!--keep-->") && out.xml.contains("n0:hint="));
    assert_eq!(out.xml.matches("@Column").count(), 1);
}

#[test]
fn entity_edits_keep_nested_settings_and_list_separators() {
    let xml = r#"<dataStoreHaul extra="1"><dataStore><uuid>s</uuid><name>Bins</name>
      <dataSourceKey>custom</dataSourceKey><entities flag="yes">
        <entity mode="x"><uuid>a</uuid><name>A</name><type>{bins}A<hint/></type><mapping/></entity>
        <!--keep--><setting/><entity><uuid>b</uuid><name>B</name><type>{bins}B</type><removed/></entity>
      </entities></dataStore><history/></dataStoreHaul>"#;
    let o = parse_object("dataStore/s.xml", xml).unwrap();
    let entities = json!([{"uuid":"c","name":"C","type":"{bins}C"},{"uuid":"a","name":"Renamed","type":"{bins}D"}]);
    let out = exported(&o, edit::data_store(&o, "Storage", "x & y", &entities).unwrap());
    assert_eq!(out.data["entities"], entities);
    assert_eq!(out.data["source"], "custom");
    assert_eq!(out.description, "x & y");
    for kept in ["<hint/>", "<mapping/>", "<!--keep--><setting/>", "<history/>", "mode=\"x\"", "flag=\"yes\""] {
        assert_eq!(out.xml.matches(kept).count(), 1, "{}", out.xml);
    }
    assert!(!out.xml.contains("<removed/>"));
    assert!(edit::data_store(&o, "Bins", "", &json!([entities[0],{"uuid":"c","name":"D","type":"{bins}D"}])).is_err());
}

#[test]
fn adding_a_store_list_or_an_entity_id_preserves_extensions() {
    for list in ["", "<entities/>", "<entities><entity><name>Bin</name><hint/></entity></entities>"] {
        let xml = format!("<dataStoreHaul><dataStore><uuid>s</uuid><name>Bins</name><setting/>{list}</dataStore></dataStoreHaul>");
        let o = parse_object("dataStore/s.xml", &xml).unwrap();
        let entities = json!([{"uuid":"","name":"Bin","type":"{bins}Bin"}]);
        let out = exported(&o, edit::data_store(&o, "Bins", "", &entities).unwrap());
        assert_eq!(out.data["entities"][0]["type"], "{bins}Bin");
        assert_ne!(out.data["entities"][0]["uuid"], "");
        assert!(out.xml.contains("<setting/>"));
        assert_eq!(out.xml.contains("<hint/>"), list.contains("<hint/>"));
    }
}

#[test]
fn portal_edits_keep_security_and_page_extensions() {
    let xml = r#"<portalHaul xmlns:a="urn:other" xmlns:p="http://www.appian.com/ae/types/2009">
      <portal p:uuid="p" name='Bins' a:mode="keep"><p:urlStub>bins</p:urlStub><p:uploads policy="x">true</p:uploads>
        <p:accentColor custom="yes">#ffeedd</p:accentColor><theme/>
        <p:pages layout="cards"><p:page id="one"><p:name>A</p:name><p:url>one</p:url>
          <p:interface p:uuid="i" a:option="x"><badge/></p:interface><p:hidden flag="h">true</p:hidden>
          <p:parameter extra="1">id</p:parameter><p:parameter>gone</p:parameter><a:feature/>
        </p:page><!--gap--><p:page id="two"><p:name>B</p:name><p:url>two</p:url><p:interface p:uuid="j"/></p:page>
        <p:page id="remove"><p:name>C</p:name><p:url>three</p:url><p:interface p:uuid="k"/></p:page></p:pages>
      </portal><roleMap extra="keep"><role name="portal_viewer" allowForAll="true"><other/></role></roleMap><history/></portalHaul>"#;
    let o = parse_object("portal/p.xml", xml).unwrap();
    let p = json!({"urlStub":"storage","published":true,"serviceAccount":"visitor","pages":[
        {"name":"B","url":"two","target":"j"},
        {"name":"A & B","url":"first","originalUrl":"one","target":"k","parameters":["q","id"],"fullWidth":true},
        {"name":"New","url":"one","originalUrl":null,"target":"i"}]});
    let out = exported(&o, edit::portal(&o, "What's here", "A & B", &p).unwrap());
    assert_eq!(out.name, "What's here");
    assert_eq!(out.description, "A & B");
    assert_eq!(out.data["roles"], o.data["roles"]);
    assert_eq!(out.data["uploads"], false);
    assert_eq!(out.data["accentColor"], "");
    assert_eq!(out.data["published"], true);
    assert_eq!(out.data["pages"][1], json!({"name":"A & B","url":"first","target":"k","fullWidth":true,"parameters":["q","id"]}));
    for kept in ["<other/>", "<history/>", "<theme/>", "<!--gap-->", "a:mode=", "policy=", "custom=", "layout=", "a:option=", "<badge/>", "flag=", "extra=\"1\"", "<a:feature/>"] {
        assert_eq!(out.xml.matches(kept).count(), 1, "{}", out.xml);
    }
    assert!(!out.xml.contains("remove") && !out.xml.contains("gone"));
    assert!(out.xml.find("id=\"two\"") < out.xml.find("id=\"one\""));
    let mut bad = p;
    bad["pages"][2]["url"] = json!("first");
    assert!(edit::portal(&o, "Bins", "", &bad).is_err());
}

#[test]
fn portal_can_grow_an_empty_page_list() {
    for pages in ["", "<pages custom='keep'/>"] {
        let xml = format!("<portalHaul><portal uuid='p' name='P'><urlStub>p</urlStub><custom/>{pages}</portal></portalHaul>");
        let o = parse_object("portal/p.xml", &xml).unwrap();
        let p = json!({"urlStub":"p","pages":[{"name":"A","url":"a","target":"i"}]});
        let out = exported(&o, edit::portal(&o, "P", "", &p).unwrap());
        assert_eq!(out.data["pages"], p["pages"]);
        assert!(out.xml.contains("<custom/>"));
        assert_eq!(out.xml.contains("custom='keep'"), !pages.is_empty());
    }
}

#[test]
fn repeated_saves_keep_settings_and_stale_renames_fail() {
    let xml = r#"<schema xmlns:x="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:bins">
      <complexType name="Bin"><sequence><element name="a" type="x:long" tag="keep"/></sequence></complexType></schema>"#;
    let o = parse_object("datatype/bin.xsd", xml).unwrap();
    let fields = json!([{"originalName":"a","name":"b","type":"Integer"}]);
    let out = exported(&o, edit::datatype(&o, "", &fields).unwrap());
    assert_eq!(out.xml, xml.replace("name=\"a\"", "name=\"b\""));
    assert!(edit::datatype(&out, "", &fields).is_err());
    let xml = r#"<portalHaul><portal uuid="p" name="P"><urlStub>p</urlStub><pages>
      <page tag="keep"><name>First</name><url>a</url><interface uuid="i"/></page>
    </pages></portal></portalHaul>"#;
    let o = parse_object("portal/p.xml", xml).unwrap();
    let p = json!({"urlStub":"p","pages":[{"originalUrl":"a","name":"First","url":"b","target":"i"}]});
    let out = exported(&o, edit::portal(&o, "P", "", &p).unwrap());
    assert_eq!(out.xml, xml.replace(">a<", ">b<"));
    assert!(edit::portal(&out, "P", "", &p).is_err());
    assert_eq!(edit::portal(&out, "P", "", &out.data).unwrap(), out.xml);
}
