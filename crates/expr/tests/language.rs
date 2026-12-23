use papillon_expr::*;
fn run(s: &str) -> Value { Ctx::new(&NullHost).run(s, &Env::root()).unwrap_or_else(|e| panic!("{s}: {e}")) }
fn is(s: &str, want: &str) { assert_eq!(run(s).to_text(), want, "{s}"); }
fn fails(s: &str, part: &str) { let e = Ctx::new(&NullHost).run(s, &Env::root()).unwrap_err(); assert!(e.message.contains(part), "{s}: {e}"); }

#[test]
fn stored_filter_depends_on_its_owner() {
    assert_eq!(refs::references(r#"#"urn:appian:user-filter:v1:desk/open""#), vec!["desk"]);
}

#[test]
fn automation_and_runtime_ids() {
    is(r#"a!automationId(automationTypes: {"OTHER","AI","RPA","NONE","INTEGRATION"})"#, "5; 3; 2; 1; 4");
    assert!(matches!(run(r#"a!automationId("AI")"#), Value::List(_)));
    fails(r#"a!automationId("PERSON")"#, "Choose");
    is(r#"{runtimetypeof(value: 2), runtimetypeof("text"), runtimetypeof(true)}"#, "1; 3; 26");
    let env = Env::root();
    for (kind, id) in [("user", 4), ("group", 5)] {
        env.set("fv", "item", Value::obj(kind, "sample"));
        assert_eq!(Ctx::new(&NullHost).run("runtimetypeof(fv!item)", &env).unwrap(), Value::Int(id));
    }
}

#[test]
fn time_pattern_distinguishes_months_and_minutes() {
    is(r#"text(datetime(2025,3,21,15,48),"mmm ddd h:mm")"#, "Mar 21st 3:48");
    is(r#"text(date(2025,3,13),"ddd")"#, "13th");
    is(r#"text(datetime(2025,2,1,15,48),"MM H:MM am/pm")"#, "02 3:48 pm");
    is(r#"text(datetime(2025,2,1,15,48),"HH:mm")"#, "15:48");
    is(r#"text(datetime(2025,3,21,15,48),"h a, MMM d")"#, "3 PM, Mar 21");
    is(r#"text(datetime(2025,3,21,15,48),"HH, dd/MM/yyyy")"#, "15, 21/03/2025");
    is(r#"text(datetime(2025,3,21,15,48),"h:mm a/p")"#, "3:48 p");
    is(r#"text(datetime(2025,2,1,15,48),"kk:mm")"#, "15:48");
}

#[test] fn arithmetic_and_precedence() {
    is("=1+2*3", "7"); is("(1+2)*3", "9"); is("2^3", "8"); is("-2+5", "3"); is("50%", "0.5"); is("10/4", "2.5");
    is("1+1&\"x\"", "2x"); is("\"a\"&\"b\"=\"AB\"", "Yes"); is("10-4-3", "3"); fails("1/0", "zero");
}
#[test] fn lists() {
    is("{1,2,3}*10", "10; 20; 30"); is("{1,1,1,1,1}+{1,2}", "2; 3; 2; 3; 2"); is("{{1,2},{3,4}}", "1; 2; 3; 4");
    is("{10,20,30}[2]", "20"); is("{10,20,30}[{2,3,2}]", "20; 30; 20"); is("1={1,2,3}", "Yes; No; No");
    assert_eq!(run("index({1,2},5,\"none\")"), Value::Null); is("index({1,2},5,9)", "9"); is("length({})", "0"); is("wherecontains({\"b\"},{\"a\",\"b\"})", "2"); fails("{1}[4]", "no item 4");
    is("union({1,2},{2,3})", "1; 2; 3"); is("remove({1,2,3},2)", "1; 3"); is("append({1},2)", "1; 2"); is("difference({1,2,3},{2})", "1; 3");
}
#[test]
fn legacy_record_filter_reads_only_the_current_record() {
    struct Filters;
    impl Host for Filters {
        fn rule_by_id(&self, id: &str) -> Option<std::sync::Arc<eval::RuleDef>> { self.rule_by_name(id) }
        fn rule_by_name(&self, name: &str) -> Option<std::sync::Arc<eval::RuleDef>> {
            let src = match name {
                "Open" => "and(rf!STATUS = \"Open\", rf!amount > 10)",
                "Outer" => "rule!Open()",
                "Private" => "local!private",
                _ => return None,
            };
            Some(std::sync::Arc::new(eval::RuleDef { uuid: name.into(), name: name.into(), kind: "rule".into(),
                params: vec![], body: eval::Body::Expr(parse(src).unwrap()) }))
        }
    }
    let ctx = Ctx::new(&Filters);
    let env = Env::root();
    env.set("local", "private", Value::Int(7));
    assert!(ctx.run("rule!Open()", &env).is_err());
    for (amount, expected) in [(11, true), (10, false)] {
        env.set("rv", "record", Value::from_json(&serde_json::json!({"status":"Open","amount":amount})));
        assert_eq!(ctx.run("rule!Outer()", &env).unwrap().truthy(), expected);
    }
    assert!(ctx.run("rule!Private()", &env).is_err());
    assert!(ctx.run("rf!missing", &env).is_err());
}

#[test] fn maps_and_fields() {
    is("{name: \"Ana\", age: 4}.name", "Ana"); is("a!map(a: a!map(b: 7)).a.b", "7"); is("{a!map(n:1),a!map(n:2)}.n", "1; 2");
    is("index(a!map(a:1),\"b\",9)", "9"); fails("a!map(a:1).b", "no field named b"); is("a!map(a:1)[\"a\"]", "1");
}
#[test] fn text_and_format() {
    is("\"say \"\"hi\"\"\"", "say \"hi\""); is("text(1234.5,\"#,##0.00\")", "1,234.50"); is("text(date(2026,3,9),\"MMM d, yyyy\")", "Mar 9, 2026");
    is("text(datetime(2026,3,9,14,5,0),\"h:mm a\")", "2:05 PM"); is("fixed(1234.567,1)", "1,234.6"); is("proper(\"ada lovelace\")", "Ada Lovelace");
    is("search(\"B\",\"abc\")", "2"); is("exact(\"a\",\"A\")", "No"); is("like(\"Papillon\",\"papi*\")", "Yes"); is("padleft(\"7\",3,\"0\")", "007"); is("split(\"a,b\",\",\")", "a; b"); is("split(\"a and b and c\",\" and \")", "a; b; c"); is("split(\"REDXbluexGREEN\",{\"x\",\"X\"})", "RED; blue; GREEN"); is("split(\"a; b\",{\"x\",\"X\"})", "a; b"); is("length(split(\"a--b-c\",{\"-\",\"--\"}))", "3");
    is("round(2.345,2)", "2.35"); is("roundup(1.1,0)", "2"); is("mod(-1,3)", "2"); is("tostring(true)", "Yes");
}
#[test] fn dates() {
    is("date(2026,1,31)+1", "2/1/2026"); is("edate(date(2026,1,31),1)", "2/28/2026"); is("date(2026,3,1)-date(2026,2,1)", "28");
    is("networkdays(date(2026,12,14),date(2026,12,18))", "5"); is("workday(date(2026,12,18),1)", "12/21/2026"); is("weekday(date(2026,12,14))", "2"); is("eomonth(date(2024,2,5),0)", "2/29/2024");
    is("tointeger(todecimal(date(2035,1,2)))", "1");
}
#[test] fn calendar() {
    is("calisworkday(date(2026,12,19))", "No");
    is("calworkdays(date(2026,12,18),date(2026,12,21))", "2");
    is("calworkdays(date(2026,12,21),date(2026,12,14))", "-6");
    is("caladddays(start_datetime: date(2026,12,21), number: -1)", "12/18/2026");
    is("caladddays(datetime(2026,12,18,12),1)", "12/21/2026 12:00 PM GMT");
    is("caladddays(datetime(2026,12,19,12),1)", "12/22/2026 9:00 AM GMT");
    is("caladddays(datetime(2026,12,19,12),0)", "12/21/2026 9:00 AM GMT");
    is("caladddays(datetime(2026,12,18,18),1)", "12/22/2026 9:00 AM GMT");
    is("calisworktime(datetime(2026,12,18,9))", "Yes");
    is("calisworktime(datetime(2026,12,18,17))", "No");
    is("caladdhours(datetime(2026,12,18,16,30),1)", "12/21/2026 9:30 AM GMT");
    is("caladdhours(datetime(2026,12,21,9),-8)", "12/18/2026 9:00 AM GMT");
    is("caladdhours(datetime(2026,12,19,9),8)", "12/21/2026 5:00 PM GMT");
    is("calworkhours(datetime(2026,12,18,16,30),datetime(2026,12,21,9,30))", "1");
    is("calworkhours(datetime(2026,12,21,11),datetime(2026,12,18,16))", "-3");
    fails("caladddays(today(), 1000000000)", "range");
    fails("calisworkday(today(), \"missing\")", "Default");
}
#[test] fn logic_and_null() {
    is("if(null,1,2)", "2"); is("and(true,{true,false})", "No"); is("or(false,1=1)", "Yes"); is("null=\"\"", "Yes"); is("a!defaultValue(null,\"x\")", "x");
    is("a!match(value: 5, equals: 4, then: \"a\", whenTrue: fv!value>4, then: \"b\", default: \"c\")", "b"); is("if({true,false},\"y\",\"n\")", "y; n"); is("choose(2,\"a\",\"b\")", "b");
}
#[test] fn loops_and_partials() {
    is("a!forEach({1,2,3}, fv!item*fv!index)", "1; 4; 9"); is("reduce(fn!sum,0,{1,2,3})", "6"); is("apply(fn!upper,{\"a\",\"b\"})", "A; B");
    is("reject(fn!isnull,{1,null,2})", "1; 2"); is("apply(fn!left(_,1),{\"ab\",\"cd\"})", "a; c"); is("any(fn!isnull,{1,null})", "Yes");
}
#[test] fn locals_comments_unicode() {
    is("/* note */ a!localVariables(local!a: 2, local!b: local!a*3, local!c, local!b & local!c)", "6"); is("with(local!x:1, local!x+1)", "2"); is("\"ñandú\"&char(33)", "ñandú!");
    fails("a!localVariables(local!a:1, local!zz)", "no local variable named zz here"); fails("ri!title", "Add it under Rule Inputs"); fails("a!textFeld(label: 1)", "Did you mean a!textField()?"); fails("a!startProcess(1)", "only run when something is saved"); fails("\"open", "quote is missing"); fails("if(1,2", "Expected )"); fails("nofunc(1)", "no function or rule named nofunc");
}
#[test] fn runaway_input_is_stopped() { assert!(parse(&"(".repeat(5000)).is_err()); assert!(parse(&"-".repeat(5000)).is_err()); }

fn find(v: &Value, label: &str) -> Option<Value> {
    match v { Value::List(l) => l.iter().find_map(|x| find(x, label)), Value::Map(m) => { if m.get("label").is_some_and(|l| l.to_text() == label) && m.contains_key("#id") { return Some(v.clone()) } m.values().find_map(|x| find(x, label)) } _ => None }
}
/// Plays a person changing a field: run its saveInto, then evaluate again.
fn act(ctx: &Ctx, src: &str, env: &Env, label: &str, value: Value) -> Value {
    let e = parse(src).unwrap();
    let ui = ctx.eval(&e, env).unwrap();
    let c = find(&ui, label).unwrap_or_else(|| panic!("no {label}"));
    if let Some(Value::Func(f)) = c.field("saveInto") { if let eval::Closure::Lazy(x, en) = &**f { ctx.exec_saves(x, en, &value).unwrap() } }
    ctx.eval(&e, env).unwrap()
}
#[test] fn saving_reevaluates_and_keeps_edits() {
    let src = "a!localVariables(local!n: 1, local!twice: local!n*2, {a!integerField(label:\"N\",value:local!n,saveInto:local!n), a!integerField(label:\"T\",value:local!twice,saveInto:local!twice), a!buttonWidget(label:\"Both\",saveInto:{a!save(local!n, local!n+1), a!save(local!twice, save!value)})})";
    let c = Ctx::new(&NullHost); let env = Env::root();
    let v = act(&c, src, &env, "N", Value::Int(5)); assert_eq!(find(&v, "T").unwrap().field("value"), Some(&Value::Int(10)));
    let v = act(&c, src, &env, "T", Value::Int(99)); assert_eq!(find(&v, "T").unwrap().field("value"), Some(&Value::Int(99)));
    let v = act(&c, src, &env, "N", Value::Int(6)); assert_eq!(find(&v, "T").unwrap().field("value"), Some(&Value::Int(12)));
}
#[test] fn saving_into_list_items_and_state_round_trip() {
    let src = "a!localVariables(local!p: {a!map(n:\"a\"),a!map(n:\"b\")}, a!forEach(local!p, a!textField(label:\"F\"&fv!index, value:fv!item.n, saveInto:fv!item.n)))";
    let c = Ctx::new(&NullHost); let env = Env::root();
    act(&c, src, &env, "F2", Value::text("z"));
    let saved = UiState::from_json(&c.ui.borrow().to_json());
    let c2 = Ctx::with_state(&NullHost, saved);
    let v = c2.run(src, &Env::root()).unwrap();
    assert_eq!(find(&v, "F2").unwrap().field("value").unwrap().to_text(), "z"); assert_eq!(find(&v, "F1").unwrap().field("value").unwrap().to_text(), "a");
}
#[test] fn layout_visibility_and_images() {
    assert!(run(r#"a!columnLayout(1/0, "1X", false())"#).is_null());
    assert!(run("a!cardLayout(contents: 1/0, showWhen: false())").is_null());
    is(r#"a!richTextImage(a!webImage("https://example.org/logo.png")).image.source"#, "https://example.org/logo.png");
    is(r#"a!documentImage(42, "Badge").altText"#, "Badge");
}
#[test] fn hidden_components_vanish() { assert!(run("a!textField(label:\"x\",showWhen:false)").is_null()); }
#[test] fn services_cannot_run_outside_a_save() { fails("a!writeRecords(records:{})", "only run when something is saved"); }

struct N; impl refs::Names for N {
    fn display(&self, id: &str) -> Option<String> { match id { "u1" => Some("rule!Hello".into()), "urn:appian:record-field:v1:r/f" => Some("recordType!Case.fields.title".into()), "urn:appian:record-type:v1:r" => Some("recordType!Case".into()), _ => None } }
    fn stored(&self, n: &str) -> Option<String> { match n { "rule!Hello" => Some("u1".into()), "recordType!Case.fields.title" => Some("urn:appian:record-field:v1:r/f".into()), "recordType!Case" => Some("urn:appian:record-type:v1:r".into()), _ => None } }
}
#[test] fn stored_and_readable_forms_round_trip() {
    let s = "#\"SYSTEM_SYSRULES_textField_v1\"( /* keep */\n  label: #\"u1\"(),\n value: ri!r[#\"urn:appian:record-field:v1:r/f\"], x: #\"missing\", y: #\"urn:appian:record-type:v1:r\")";
    let d = refs::to_display(s, &N).unwrap();
    assert_eq!(d, "a!textField( /* keep */\n  label: rule!Hello(),\n value: ri!r[recordType!Case.fields.title], x: #\"missing\", y: recordType!Case)");
    assert_eq!(refs::to_stored(&d, s, &N).unwrap(), s);
}
#[test] fn arrow_saves_and_dot_brackets() {
    let src = "a!localVariables(local!l: {1,2,3}, {a!textField(label:\"Drop\",saveInto: local!l << remove(local!l,_)), a!textField(label:\"L\",value: joinarray(local!l,\",\"))})";
    let c = Ctx::new(&NullHost); let v = act(&c, src, &Env::root(), "Drop", Value::Int(2));
    assert_eq!(find(&v, "L").unwrap().field("value").unwrap().to_text(), "1,3");
    is("a!map(a:{5,6}).[\"a\"].[2]", "6");
}

#[test]
fn record_fields_can_name_arguments_without_quotes() {
    for e in ["recordType!A(recordType!A.fields.name: 1, recordType!A.relationships.b.fields.c: 2)", "recordType!A('recordType!A.fields.name': 1)"] {
        let x = papillon_expr::parse(e).unwrap();
        let papillon_expr::ExprKind::Call(_, a) = &x.kind else { panic!() };
        assert_eq!(a[0].name.as_deref(), Some("recordType!A.fields.name"));
    }
    // Not a name: the value of a positional argument
    papillon_expr::parse("f(recordType!A.fields.name, 1)").unwrap();
}

#[test]
fn newer_function_references() {
    use papillon_expr::eval::sysrule;
    assert_eq!(sysrule("urn:appian:function:v1:a:update"), Some("update"));
    assert_eq!(sysrule("urn:appian:function:v1:a:isusermemberofgroup?okey=a!isUserMemberOfGroup"), Some("isUserMemberOfGroup"));
    assert_eq!(sysrule("SYSTEM_SYSRULES_textField_v1"), Some("textField"));
}

#[test]
fn utility_plugins() {
    is(r#"reversestring("café")"#, "éfac");
    is(r#"striphtml("<p>Hello</p>")"#, "Hello");
    is(r#"fromjson(tojson(a!map(x: 42))).x"#, "42");
    is(r#"base64encode("café")"#, "Y2Fmw6k=");
    is(r#"decodebase64("Y2Fmw6k=")"#, "café");
    is(r#"encodebase64string(stringToEncode: "abc")"#,"YWJj");
    is(r#"decodebase64string(base64String: "YWJj")"#,"abc");
    is(r#"decodehexstring("636166c3a9")"#,"café");
    is(r#"hex2base64("616263")"#,"YWJj");
    fails(r#"decodehexstring("é")"#,"Invalid hex");
    is(r#"isvalidjson("{")"#,"No");
    is(r#"jsonpath("[1,2]","$[1]")"#,"2");
    is(r#"jsonpathifexists("[1]","$[2]","missing")"#,"missing");
    fails(r#"base64decode("!")"#, "Base64");
    is(r#"hashvalue("abc","SHA-256")"#, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    fails(r#"hashvalue("abc","unknown")"#, "Choose");
}

#[test] fn regular_expression_plugin() {
    // Java syntax that Rust's own regex lacks, as a real application uses it
    is(r#"regexallmatches("PF([0-9])(?![0-9])|PF([0-9]{2})(?![0-9])", "PF1 + PF23 - PF456")"#, "PF1; PF23");
    is(r#"regexmatch("^[A-Z]{3}-\d+$", "ABC-12")"#, "Yes");
    is(r#"regexmatch("abc", "xABCx")"#, "No");
    is(r#"regexmatch("abc", "xABCx", "i")"#, "Yes");
    is(r#"regexmatch("abc", "xABCx", true)"#, "Yes");
    is(r#"regexfirstmatch("\d+", "a12b345")"#, "12");
    is(r#"regexfirstmatch("\d+", "none")"#, "");
    is(r#"regexreplaceall("(\w+)@(\w+)", "ana@one ben@two", "$2:$1")"#, "one:ana two:ben");
    is(r#"regexreplacefirst(pattern:"(a)", text:"Aa", replacement:"[$1]", flags:"i")"#, "[A]a");
    is(r#"regexreplacefirst("z", "abc", "x")"#, "abc");
    is(r#"joinarray(regexsplit("[,;]", "α,,β;"), "|")"#, "α||β|");
    is(r#"joinarray(regexsplit("(?=.)", "αβ"), "|")"#, "α|β");
    fails(r#"regexsplit("(", "x")"#, "can't be read");
    fails(r#"regexmatch("(", "x")"#, "can't be read");
    fails(r#"regexmatch("a", "x", "q")"#, "Unknown regular expression flag");
    // Catastrophic backtracking stops with an error instead of hanging or panicking
    fails(r#"regexreplaceall("(a+)+\1b", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "x")"#, "gave up");
}
#[test] fn email_addresses() {
    is(r#"validateemailaddress("ana.moreau@example.com")"#, "Yes");
    is(r#"validateemailaddress({"a@b.co", "no at sign", "a@b", "a b@c.de", "a@@b.de", ".a@b.de"})"#, "Yes; No; No; No; No; No");
}
#[test] fn older_names_for_components_and_services() {
    let v = run(r#"#"SYSTEM_SYSRULES_sectionLayoutColumns"(label: "Details", columns: {a!columnLayout(contents: {})})"#);
    assert_eq!(v.field("#t").unwrap().to_text(), "sectionLayout");
    assert_eq!(v.field("label").unwrap().to_text(), "Details");
    assert_eq!(v.field("contents").unwrap().field("#t").unwrap().to_text(), "columnsLayout");
    assert_eq!(papillon_expr::eval::sysrule("SYSTEM_SYSRULES_startProcess3"), Some("startProcess"));
    assert_eq!(papillon_expr::eval::sysrule("SYSTEM_SYSRULES_textField_v1"), Some("textField"));
    assert_eq!(papillon_expr::eval::sysrule("SYSTEM_SYSRULES_log10"), Some("log10"));
}

#[test]
fn translation_strings() {
    struct Language;
    impl Host for Language {
        fn name_ref(&self, domain: &str, name: &str) -> Option<Value> {
            (domain == "translation" && name == "Messages").then(|| Value::map([("hello".into(), Value::text("Bonjour"))].into()))
        }
    }
    let ctx = Ctx::new(&Language);
    for src in ["translation!Messages.hello", "a!translationText(translation!Messages.hello)",
                r#"a!translationText(translationSet: "Messages", key: "hello")"#] {
        assert_eq!(ctx.run(src, &Env::root()).unwrap().to_text(), "Bonjour");
    }
}

#[test]
fn saving_into_a_field_of_an_empty_record_input_makes_that_record() {
    struct Form;
    impl Host for Form {
        fn rule_by_id(&self, id: &str) -> Option<std::sync::Arc<eval::RuleDef>> { self.rule_by_name(if id == "f" { "F" } else { id }) }
        fn rule_by_name(&self, name: &str) -> Option<std::sync::Arc<eval::RuleDef>> {
            (name == "F").then(|| std::sync::Arc::new(eval::RuleDef { uuid: "f".into(), name: "F".into(), kind: "interface".into(),
                params: vec![("r".into(), "{urn:com:appian:recordtype:datatype}rt1".into())],
                body: eval::Body::Expr(parse("{a!textField(label: \"Name\", value: ri!r.name, saveInto: ri!r.name), a!textField(label: \"Id\", value: ri!r.id)}").unwrap()) }))
        }
    }
    let c = Ctx::new(&Form); let env = Env::root();
    // ri!r.id would fail on a plain map without an id, as it did before
    let v = act(&c, "a!localVariables(local!r, rule!F(r: local!r))", &env, "Name", Value::text("Ann"));
    assert_eq!(find(&v, "Name").unwrap().field("value").unwrap().to_text(), "Ann");
    assert!(find(&v, "Id").unwrap().field("value").is_none_or(|x| x.is_null()));
}

#[test]
fn time_zones() {
    is(r#"offsetFromGMT(date(2025,1,1),"America/New_York")"#, "-300");
    is(r#"offsetFromGMT(date(2025,7,1),"America/New_York")"#, "-240");
    is(r#"hour(gmt(datetime(2025,11,2,1,30),"America/New_York"))"#, "5");
    fails(r#"gmt(datetime(2025,3,9,2,30),"America/New_York")"#, "does not exist");
    is(r#"minute(local(datetime(2025,1,1),"GMT+05:45"))"#, "45");
    is("hour(gmt(datetime(2025,1,1),-120))", "2");
}

#[test]
fn builder_compatibility() {
    is("multinomial(1, {2, 3})", "60");
    is("isnegativeinfinity(-infinity())", "Yes");
    is("ispositiveinfinity({infinity(),0})", "Yes; No");
    is("gcd({24, 0}, 18)", "6");
    is("lcm(6, 10, 15)", "30");
    is("lcm(0, 0)", "0");
    fails("gcd(3, -1)", "non-negative");
    fails("factdouble(-1)", "integer");
    is("factdouble(5.5)", "15");
    for expr in ["gcd(12,18)", "lcm(2,3)", "multinomial(2.9,2)"] {
        assert!(matches!(run(expr), Value::Int(6)), "{expr}");
    }
    fails("multinomial(40,40)", "overflow");
    fails("multinomial(-0.5,2)", "non-negative");
    fails("factdouble(-0.5)", "integer");
    is("factdouble({0, 5, 6})", "1; 15; 48");
    is("round(sqrtpi(pi()), 4)", "3.1416");
    is("round(a!distanceBetween(0,0,0,1), 0)", "111195");
    fails("a!distanceBetween(91,0,0,0)", "latitude");
    is(r#"a!jsonPath(value: "{""x"": [1,2]}", expression: "$.x[1]")"#, "2");
    is(r#"a!jsonPath("[{""x"":1}]", "$[*].x")"#, "[1]");
    is(r#"a!jsonPath("{""a:b"":""x""}", "$['a:b']")"#, r#""x""#);
    is(r#"a!jsonPath("[{""n"":1},{""n"":3}]", "$[?(@.n > 1)].n")"#, "[3]");
    fails(r#"a!jsonPath("{}", "$[")"#, "JSONPath");
    is("a!isNativeMobile()", "No");
    let mut ctx = Ctx::new(&NullHost);
    for (width, phone) in [(480,true), (481,false)] {
        ctx.page_width = Some(width);
        assert_eq!(ctx.run(r#"a!isPageWidth(pageWidths: {"PHONE","DESKTOP"})"#, &Env::root()).unwrap().truthy(), phone);
    }
    is(r#"a!httpFormPart(name:"file", contentType:"text/plain", value:"hello").value"#, "hello");
    is(r#"a!recordFilterChoices({"Open","Closed"},{1,2}).choiceValues[2]"#, "2");
}

#[test]
fn integration_callbacks_only_run_on_save_and_only_for_the_matching_outcome() {
    struct Echo;
    impl Host for Echo {
        fn rule_by_id(&self, id: &str) -> Option<std::sync::Arc<RuleDef>> { self.rule_by_name(id) }
        fn rule_by_name(&self, name: &str) -> Option<std::sync::Arc<RuleDef>> {
            Some(std::sync::Arc::new(RuleDef { uuid: name.into(), name: name.into(), kind: "integration".into(),
                params: vec![("mode".into(), "Text".into())], body: eval::Body::Native }))
        }
        fn native(&self, _: &RuleDef, args: &value::Fields, saving: bool) -> Result<Value> {
            assert!(saving);
            assert_eq!(args.len(), 1);
            match args["mode"].to_text().as_str() {
                "yes" => Ok(run("a!map(success:true,result:a!map(text:\"answer\"))")),
                "no" => Ok(run("a!map(success:false,error:a!map(title:\"Rejected\",message:\"declined\"))")),
                "down" => Ok(run(r#"a!map(success:false,error:a!map(title:"Integration unavailable",message:"offline"))"#)),
                _ => Err(ExprError::new("bad configuration")),
            }
        }
    }
    for (mode, expected) in [("yes","answer"), ("no","Rejected: declined"), ("down","Integration unavailable: offline")] {
        let src = r#"a!localVariables(local!note,{
            a!textField(label:"Note",value:local!note),
            a!buttonWidget(label:"Ask",saveInto:rule!Echo(mode:save!value,
                onSuccess:a!save(local!note,fv!result.text),onError:a!save(local!note,fv!error.title & ": " & fv!error.message)))})"#;
        let ctx = Ctx::new(&Echo);
        let result = act(&ctx, src, &Env::root(), "Ask", Value::text(mode));
        assert_eq!(find(&result, "Note").unwrap().field("value").unwrap().to_text(), expected);
        assert!(ctx.run("rule!Echo(onSuccess:a!save(local!note,1))", &Env::root()).unwrap_err().message.contains("saveInto"));
        let bad = parse(r#"rule!Echo(mode:"bad",onError:a!save(local!note,1))"#).unwrap();
        assert!(ctx.exec_saves(&bad, &Env::root(), &Value::Null).unwrap_err().message.contains("bad configuration"));
        assert!(!ctx.saving.get());
        let direct = r#"a!localVariables(local!note,{a!textField(label:"Note",value:local!note.result.text),
            a!buttonWidget(label:"Ask",saveInto:a!save(local!note,rule!Echo("yes")))})"#;
        let result = act(&ctx, direct, &Env::root(), "Ask", Value::Null);
        assert_eq!(find(&result,"Note").unwrap().field("value").unwrap().to_text(),"answer");
        assert!(!ctx.saving.get());
    }
}

#[test]
fn integration_callbacks_answer_a_web_api() {
    struct Echo;
    impl Host for Echo {
        fn rule_by_id(&self, id: &str) -> Option<std::sync::Arc<RuleDef>> { self.rule_by_name(id) }
        fn rule_by_name(&self, name: &str) -> Option<std::sync::Arc<RuleDef>> {
            Some(std::sync::Arc::new(RuleDef { uuid: name.into(), name: name.into(), kind: "integration".into(), params: vec![], body: eval::Body::Native }))
        }
        fn native(&self, _: &RuleDef, _: &value::Fields, _: bool) -> Result<Value> { Ok(run("a!map(success:true,result:a!map(text:\"answer\"))")) }
    }
    let ctx = Ctx::new(&Echo);
    ctx.saving.set(true);
    let r = ctx.run(r#"rule!Echo(onSuccess:a!httpResponse(statusCode:201,body:fv!result.text),onError:a!httpResponse(statusCode:502))"#, &Env::root()).unwrap();
    assert_eq!(r.field("statusCode").unwrap().to_text(), "201");
    assert_eq!(r.field("body").unwrap().to_text(), "answer");
}

#[test]
fn explicit_refresh_only_when_selected_value_changes() {
    let src = r#"a!localVariables(local!n:1, local!trigger:0,
        local!copy:a!refreshVariable(value:local!n,refreshOnReferencedVarChange:false,refreshOnVarChange:mod(local!trigger,2)),
        {a!integerField(label:"N",saveInto:local!n),a!integerField(label:"Trigger",saveInto:local!trigger),
         a!integerField(label:"Copy",value:local!copy)})"#;
    let c = Ctx::new(&NullHost);
    let change = |label, v| find(&act(&c, src, &Env::root(), label, Value::Int(v)), "Copy").unwrap().field("value").unwrap().int();
    assert_eq!(change("N", 7), Some(1));
    assert_eq!(change("Trigger", 2), Some(1));
    assert_eq!(change("Trigger", 3), Some(7));
    fails("a!localVariables(local!x:a!refreshVariable(value:1,refreshAlways:1/0),local!x)", "zero");
}

#[test]
fn nested_rows_after_removal() {
    let src = r#"a!localVariables(local!groups:{
        a!map(name:"A",nums:{1,2}),a!map(name:"B",nums:{3,4,5}),a!map(name:"C",nums:{6,7})},
        {a!buttonWidget(label:"Drop",saveInto:a!save(local!groups,remove(local!groups,1))),
         a!buttonWidget(label:"Bump",saveInto:a!forEach(local!groups,
            a!forEach(fv!item.nums,a!save(fv!item,fv!item+fv!index)))),
         a!forEach(local!groups,a!localVariables(local!outer:fv!item.name & fv!index,
            {a!forEach(fv!item.nums,a!integerField(label:local!outer & "/" & fv!index,
                value:fv!item,saveInto:fv!item,validations:if(fv!item<0,"Fix " & fv!index,null))),
             a!textField(label:"Group" & fv!index,value:fv!item.name)}))})"#;
    let ctx = Ctx::new(&NullHost);
    let env = Env::root();
    let ui = act(&ctx, src, &env, "Drop", Value::Null);
    assert_eq!(find(&ui,"Group1").unwrap().field("value"), Some(&Value::text("B")));
    let ui = act(&ctx, src, &env, "B1/2", Value::Int(-8));
    assert_eq!(find(&ui,"B1/2").unwrap().field("validations"), Some(&Value::text("Fix 2")));
    let ui = act(&ctx, src, &env, "Bump", Value::Null);
    for (label, value) in [("B1/1",4),("B1/2",-6),("B1/3",8),("C2/1",7),("C2/2",9)] {
        assert_eq!(find(&ui,label).unwrap().field("value"), Some(&Value::Int(value)), "{label}");
    }
}

#[test]
fn later_saves_read_the_edited_item() {
    let src = r#"a!localVariables(local!rows:{a!map(n:1),a!map(n:2)},local!seen:0,
        {a!forEach(local!rows,a!integerField(label:"Row"&fv!index,value:fv!item.n,
          saveInto:{fv!item.n,a!save(local!seen,fv!item.n)})),
         a!integerField(label:"Seen",value:local!seen)})"#;
    let ui = act(&Ctx::new(&NullHost), src, &Env::root(), "Row2", Value::Int(9));
    assert_eq!(find(&ui,"Row1").unwrap().field("value"), Some(&Value::Int(1)));
    assert_eq!(find(&ui,"Row2").unwrap().field("value"), Some(&Value::Int(9)));
    assert_eq!(find(&ui,"Seen").unwrap().field("value"), Some(&Value::Int(9)));
}

#[test]
fn subset_identifiers_and_row_saves() {
    let src = r#"a!localVariables(local!page:a!dataSubset(data:{10,20},identifiers:{42,91},totalCount:-1,startIndex:6),
        {a!buttonWidget(label:"Add",saveInto:a!forEach(local!page,a!save(fv!item,fv!item+fv!identifier))),
         a!forEach(local!page,a!integerField(label:"Row"&fv!identifier,value:fv!item,saveInto:fv!item))})"#;
    let c = Ctx::new(&NullHost);
    let v = act(&c, src, &Env::root(), "Row91", Value::Int(4));
    assert_eq!(find(&v,"Row91").unwrap().field("value"),Some(&Value::Int(4)));
    let v = act(&c, src, &Env::root(), "Add", Value::Null);
    assert_eq!(find(&v,"Row42").unwrap().field("value"),Some(&Value::Int(52)));
    assert_eq!(find(&v,"Row91").unwrap().field("value"),Some(&Value::Int(95)));
}

#[test]
fn text_occurrences_and_week_boundaries() {
    is(r#"substitute({"ééé","é"},"é","!",2)"#, "é!é; é");
    is(r#"substitute(newText:"X",oldText:"ab",text:"abab")"#,"XX");
    is("weeknum(date(2023,1,2),2)", "2");
    is("weeknum(date(2023,1,2))", "1");
    is("isoweeknum({date(2021,1,1),date(2021,1,4)})", "53; 1");
    is("networkdays(endDate:date(2024,1,8),startDate:date(2024,1,5),holidays:date(2024,1,8))", "1");
}

#[test]
fn refresh_deadlines_survive_round_trip_and_edits() {
    for (minutes, ms) in [("0.5",30000),("1",60000),("2",120000),("5",300000),("10",600000),("30",1800000),("60",3600000)] {
        let src = format!("a!localVariables(local!x:a!refreshVariable(value:ri!n,refreshOnReferencedVarChange:false,refreshInterval:{minutes}),local!x)");
        let env = Env::root();
        let mut c = Ctx::new(&NullHost);
        for (now, n, want) in [(1,1,1),(ms,2,1),(ms+1,3,3),(ms+2,4,3)] {
            c.now_ms = now;
            env.set("ri","n",Value::Int(n));
            assert_eq!(c.run(&src,&env).unwrap().int(), Some(want));
            let state = c.ui.borrow().to_json();
            c = Ctx::with_state(&NullHost, UiState::from_json(&state));
        }
    }
    fails("a!localVariables(local!x:a!refreshVariable(value:1,refreshInterval:3),local!x)", "refreshInterval");
    let mut c = Ctx::new(&NullHost);
    let env = Env::root();
    let src = r#"a!localVariables(local!x:a!refreshVariable(value:ri!n,refreshAfter:{"RECORD_ACTION"},refreshOnReferencedVarChange:false),local!x)"#;
    env.set("ri","n",Value::Int(1));
    assert_eq!(c.run(src,&env).unwrap().int(),Some(1));
    env.set("ri","n",Value::Int(2));
    assert_eq!(c.run(src,&env).unwrap().int(),Some(1));
    c.record_action = true;
    assert_eq!(c.run(src,&env).unwrap().int(),Some(2));
}

#[test]
fn named_formats_and_midnight() {
    is(r#"text(datetime(2026,3,9,14,5,0),"default")"#, "Mar 9, 2026, 2:05 PM");
    is(r#"text(date(2026,3,9),"short")"#, "3/9/26");
    is(r#"text(date(2026,3,9),"full")"#, "Monday, March 9, 2026");
    for t in ["12/17/2026 00:00 AM", "12/17/2026 00:00:00 AM", "12/17/2026 12:00 AM", "12/17/2026 00:00"] { is(&format!("todatetime(\"{t}\")=datetime(2026,12,17)"), "Yes"); }
    is(r#"todatetime("12/17/2026 02:30:15 PM")=datetime(2026,12,17,14,30,15)"#, "Yes");
}

#[test]
fn decisions_return_what_their_outputs_and_hit_policy_say() {
    let decide = |policy: &str, outs: &str, n: i64| run(&format!(r#"a!dd_exr(decisionDefinition: {{hitPolicy: "{policy}", inputs: {{{{id: 1, name: "n"}}}}, outputs: {{{outs}}}, rules: {{
        {{inputs: {{{{decisionInputId: 1, operator: {{operator: "EQUALS", value1: 1}}}}}}, outputs: {{{{decisionOutputId: 1, value: "a"}}, {{decisionOutputId: 2, value: 10}}}}}},
        {{inputs: {{{{decisionInputId: 1, operator: {{operator: "EQUALS", value1: 1}}}}}}, outputs: {{{{decisionOutputId: 1, value: "b"}}, {{decisionOutputId: 2, value: 20}}}}}}}}}},
        executionInputs: {{{{decisionInputId: 1, value: {n}}}}})"#));
    let (one, two) = (r#"{id: 1, name: "tier"}"#, r#"{id: 1, name: "tier"}, {id: 2, name: "fee"}"#);
    assert_eq!(decide("FIRST", one, 1), Value::text("a"));
    assert_eq!(decide("FIRST", two, 1).field("fee"), Some(&Value::Int(10)));
    assert_eq!(decide("RULE_ORDER", one, 1).items(), vec![Value::text("a"), Value::text("b")]);
    assert_eq!(decide("RULE_ORDER", two, 1).items()[1].field("fee"), Some(&Value::Int(20)));
    assert!(decide("FIRST", one, 2).is_null());
    assert!(decide("RULE_ORDER", one, 2).is_empty());
}

#[test]
fn maps_take_the_shape_of_a_custom_data_type_input() {
    struct Types;
    const ITEM: &str = "{urn:test}Item";
    impl Host for Types {
        fn type_fields(&self, id: &str) -> Vec<(String, String)> { if id == ITEM { vec![("title".into(), "Text".into()), ("qty".into(), "Integer".into())] } else { vec![] } }
        fn rule_by_id(&self, id: &str) -> Option<std::sync::Arc<eval::RuleDef>> { self.rule_by_name(id) }
        fn rule_by_name(&self, name: &str) -> Option<std::sync::Arc<eval::RuleDef>> {
            let (ty, src) = match name { "one" => (ITEM.to_string(), "ri!x.qty + 1 & isnull(ri!x.title)"), "many" => (format!("{ITEM}?list"), "ri!x.title"), _ => return None };
            Some(std::sync::Arc::new(eval::RuleDef { uuid: name.into(), name: name.into(), kind: "rule".into(), params: vec![("x".into(), ty)], body: eval::Body::Expr(parse(src).unwrap()) }))
        }
    }
    let c = Ctx::new(&Types);
    // Field names match without case, numbers are read as declared, and a field left out is null
    assert_eq!(c.run(r#"rule!one({QTY: "3"})"#, &Env::root()).unwrap().to_text(), "4Yes");
    assert_eq!(c.run(r#"rule!many({{title: "a"}, {title: "b"}})"#, &Env::root()).unwrap().to_text(), "a; b");
}

#[test]
fn midnight_filter_and_single_decision_result() {
    assert_eq!(run(r#"todatetime("02/05/2026 00:00 AM")"#).datetime(), run(r#"todatetime("02/05/2026 12:00 AM")"#).datetime());
    fails(r#"todatetime("02/05/2026 25:00 AM")"#, "date and time");
    let src = r#"a!dd_exr(decisionDefinition:a!map(outputs:{a!map(id:1,name:"output")},defaultOutputs:{a!map(decisionOutputId:1,value:{"first","second"})}), executionInputs:{})"#;
    assert_eq!(run(src).items().len(), 2);
    assert_eq!(run(&src.replace("output\"", "grade\"")).items().len(), 2);
}

#[test]
fn pie_links_see_the_selected_group_and_have_distinct_ids() {
    struct Counts;
    impl Host for Counts {
        fn query(&self, _: &str, args: &value::Fields) -> Result<QueryResult> {
            let agg = &args["fields"];
            assert_eq!(agg.field("measures").unwrap().items()[0].field("function").unwrap().to_text(), "COUNT");
            Ok(QueryResult { rows: vec![run(r#"a!map(g0:"north",m0:4)"#), run(r#"a!map(g0:"south",m0:1)"#)], ..Default::default() })
        }
    }
    let src = r#"a!pieChartField(data:a!recordData(), config:a!pieChartConfig(primaryGrouping:a!grouping(field:"area",alias:"region"), link:a!dynamicLink(value:fv!selection.region)))"#;
    let pie = Ctx::new(&Counts).run(src, &Env::root()).unwrap();
    let slices = pie.field("series").unwrap().items();
    let link = |i: usize, k: &str| slices[i].field("links").unwrap().items()[0].field(k).unwrap().to_text();
    assert_eq!(link(0, "value"), "north");
    assert_eq!(link(1, "value"), "south");
    assert_ne!(link(0, "#id"), link(1, "#id"));
}

#[test]
fn less_common_text_date_and_math_functions() {
    for (src, want) in [
        (r#"charat("lantern", 3)"#, "n"), (r#"charat("lantern", 9)"#, ""), (r#"initcap("harbour master's log")"#, "Harbour Master's Log"),
        (r#"insertkeyval({"berth","depth"}, {"4","9"})"#, "[berth=4][depth=9]"), (r#"keyval("[berth=4][depth=9]", "depth", "=", "]")"#, "9"),
        (r#"keyval("a:1;b:2", {"b","z"}, ":", ";")"#, "2; "), (r#"tohtml("<b>R&D</b>")"#, "&lt;b&gt;R&amp;D&lt;/b&gt;"),
        (r#"cents(1250.5)"#, "1,250.50¢"), (r#"midb("lantern", 2, 3)"#, "ant"), (r#"searchb("TER", "lantern")"#, "4"), (r#"replaceb("lantern", 1, 1, "c")"#, "cantern"),
        (r#"text(userdate(2026, 2, 3), "yyyy-mm-dd")"#, "2026-02-03"), (r#"text(userdatevalue("2026-02-03"), "yyyy-mm-dd")"#, "2026-02-03"),
        ("avedev(1, 2, 3, 6)", "1.5"), ("round(atanh(tanh(0.5)), 6)", "0.5"), ("round(asinh(sinh(2)), 6)", "2"),
        (r#"rept("ab", 3)"#, "ababab"), (r#"padleft("7", 3, "0")"#, "007"),
    ] { assert_eq!(run(src).to_text(), want, "{src}"); }
}

#[test]
fn runaway_values_are_errors() {
    for src in [r#"rept(rept("abcdefghij", 100000), 100000)"#, r#"padleft("", 10000, rept("a", 100000))"#,
        r#"joinarray(enumerate(100000), rept("a", 100000))"#, r#"reduce(fn!concat, rept("a", 1000000), enumerate(100), rept("b", 1000000))"#,
        r#"substitute(rept("a", 100000), "a", rept("b", 100000))"#, r#"rept("a", 9000000) & rept("b", 9000000)"#] { fails(src, "longer than"); }
    fails("repeat(100000, repeat(100000, 1))", "more than");
    for src in ["today() + 900000000000000", "now() - 1e300", "date(2026, 1, 900000000000000)"] { fails(src, "too far away"); }
}

#[test]
fn runaway_expressions_are_refused_without_running_out_of_stack() {
    // Request threads have this much. Building and dropping a tree must fit in far less
    std::thread::Builder::new().stack_size(2 << 20).spawn(|| {
        for src in ["-".repeat(50_000) + "1", "1".to_string() + &"+1".repeat(50_000), "1".to_string() + &"%".repeat(50_000),
            "a".to_string() + &".b".repeat(50_000), "(".repeat(200) + "1" + &("+1".repeat(900) + ")").repeat(200)] {
            let m = papillon_expr::parse(&src).unwrap_err().message;
            assert!(m.contains("nested too deeply") || m.contains("too many"), "{m}");
        }
        assert!(papillon_expr::parse(&("1".to_string() + &"+1".repeat(900))).is_ok());
        let long = papillon_expr::parse(&("\"a\"".to_string() + &" & \"b\"".repeat(1200))).unwrap_err();
        assert!(long.message.contains("too many & operators") && long.message.contains("concat()"), "{}", long.message);
        assert!(long.span.unwrap().0 < 6000, "the error points at the operator, not the end");
    }).unwrap().join().unwrap();
    struct Loop;
    impl Host for Loop {
        fn rule_by_name(&self, name: &str) -> Option<std::sync::Arc<eval::RuleDef>> { self.rule_by_id(name) }
        fn rule_by_id(&self, _: &str) -> Option<std::sync::Arc<eval::RuleDef>> {
            Some(std::sync::Arc::new(eval::RuleDef { uuid: "again".into(), name: "again".into(), kind: "rule".into(), params: vec![("a".into(), "".into()), ("b".into(), "".into())],
                body: eval::Body::Expr(papillon_expr::parse("reduce(rule!again, 0, {1, 2})").unwrap()) }))
        }
    }
    std::thread::Builder::new().stack_size(papillon_expr::STACK).spawn(|| {
        let e = Ctx::new(&Loop).run("rule!again(1, 2)", &Env::root()).unwrap_err();
        assert!(e.message.contains("calling itself"), "{}", e.message);
    }).unwrap().join().unwrap();
}

#[test]
fn long_joins_stop_before_they_use_up_memory() {
    let run = |src: &str| Ctx::new(&NullHost).run(src, &Env::root());
    for src in ["joinarray(repeat(100000, rept(\"a\", 10000000)), \"\")", "insertkeyval(enumerate(1000000), {}, rept(\"a\", 10000000))",
        "insertquestions(repeat(100000, rept(\"a\", 10000000)))", "insertkey(repeat(1000, \"a\"), rept(\"x\", 9000000), \"\")"] {
        assert!(run(src).unwrap_err().message.contains("10,000,000 bytes"), "{src}");
    }
    assert!(run("find(\"z\", rept(\"x\", 10000000), enumerate(1000000) + 1)").unwrap_err().message.contains("too much work"));
    assert_eq!(run("joinarray({1, 2, 3}, \", \")").unwrap(), Value::text("1, 2, 3"));
}

#[test]
fn record_choices_keep_sort_and_check_only_missing_saved_keys() {
    struct Zones { fail_lookup: bool }
    impl Host for Zones {
        fn stored_ref(&self, id: &str) -> Option<Value> {
            Some(Value::obj(if id == "z" { "recordType" } else { "recordField" }, id))
        }
        fn field_path(&self, id: &str) -> Option<Vec<String>> { Some(vec![id[2..].into()]) }
        fn query(&self, kind: &str, args: &value::Fields) -> Result<QueryResult> {
            assert_eq!(kind, "queryrecordtype");
            let page = &args["pagingInfo"];
            assert_eq!(page.field("startIndex"), Some(&Value::Int(1)));
            assert_eq!(page.field("batchSize"), Some(&Value::Int(5000)));
            assert_eq!(page.field("sort").unwrap().field("ascending"), Some(&Value::Bool(false)));
            let filters = args["filters"].items();
            assert_eq!(filters[0].field("field").unwrap().to_text(), "active");
            let row = |i| Value::map([("id".into(), Value::Int(i)), ("name".into(), Value::text(format!("Zone {i}")))].into());
            let rows = if filters.len() == 1 {
                (4..=5003).rev().map(row).collect()
            } else {
                assert_eq!(filters.len(), 2);
                assert_eq!(filters[1].field("operator").unwrap().to_text(), "in");
                assert_eq!(filters[1].field("value").unwrap().items(), vec![Value::Int(2), Value::Int(1)]);
                if self.fail_lookup { return Err(ExprError::new("Cannot filter this field")) }
                // A duplicate and a stray row must not expand the offered keys.
                vec![row(2), row(2), row(3)]
            };
            Ok(QueryResult { rows, ..Default::default() })
        }
    }
    let src = r##"a!checkboxField(
        data:a!recordData(recordType:#"z", filters:a!queryFilter("active","=",true()), sort:a!sortInfo(#"z/id",false())),
        choiceLabel:#"z/name", choiceValue:#"z/id", value:{4,2,1})"##;
    let field = Ctx::new(&Zones { fail_lookup: false }).run(src, &Env::root()).unwrap();
    let keys = field.field("choiceValues").unwrap().items();
    assert_eq!(keys.len(), 5001);
    assert_eq!(keys[0], Value::Int(5003));
    assert_eq!(&keys[4999..], &[Value::Int(4), Value::Int(2)]);
    assert_eq!(field.field("choiceLabels").unwrap().items()[5000], Value::text("Zone 2"));
    let err = Ctx::new(&Zones { fail_lookup: true }).run(src, &Env::root()).unwrap_err();
    assert!(err.message.contains("Cannot filter this field"));
}

#[test]
fn values_cannot_nest_without_limit() {
    // Each step wraps the last result one level deeper. Without a limit, encoding or dropping it overflows the stack
    fails(r#"reduce(a!update(a!map(), "k", _), 0, enumerate(100000))"#, "more than 100 levels deep");
    fails(r#"reduce(a!update(a!map(), "k", _), 0, enumerate(150))"#, "more than 100 levels deep");
    // Ordinary depth and wide values are fine
    assert!(run(r#"reduce(a!update(a!map(), "k", _), 0, enumerate(90))"#).to_json().is_object());
    // A partly applied function holding the last one nests too
    struct Wrap;
    impl Host for Wrap {
        fn rule_by_name(&self, name: &str) -> Option<std::sync::Arc<eval::RuleDef>> { self.rule_by_id(name) }
        fn rule_by_id(&self, _: &str) -> Option<std::sync::Arc<eval::RuleDef>> {
            Some(std::sync::Arc::new(eval::RuleDef { uuid: "wrap".into(), name: "wrap".into(), kind: "rule".into(), params: vec![("a".into(), "".into()), ("b".into(), "".into())],
                body: eval::Body::Expr(papillon_expr::parse("rule!wrap(ri!a, _)").unwrap()) }))
        }
    }
    let e = Ctx::new(&Wrap).run("reduce(rule!wrap, null, enumerate(100000))", &Env::root()).unwrap_err();
    assert!(e.message.contains("levels deep"), "{}", e.message);
    // A save kept for later holds the variables it can see, including the last result,
    struct Keep;
    impl Host for Keep {
        fn rule_by_name(&self, name: &str) -> Option<std::sync::Arc<eval::RuleDef>> { self.rule_by_id(name) }
        fn rule_by_id(&self, _: &str) -> Option<std::sync::Arc<eval::RuleDef>> {
            Some(std::sync::Arc::new(eval::RuleDef { uuid: "keep".into(), name: "keep".into(), kind: "rule".into(), params: vec![("a".into(), "".into()), ("b".into(), "".into())],
                body: eval::Body::Expr(papillon_expr::parse("a!textField(label: \"x\", saveInto: ri!a)").unwrap()) }))
        }
    }
    // so freeing the chain must not recurse through those scopes
    std::thread::Builder::new().stack_size(8 << 20).spawn(|| {
        let v = Ctx::new(&Keep).run("reduce(rule!keep, null, enumerate(300000))", &Env::root()).unwrap();
        // and printing it for a log stays shallow too
        assert!(format!("{v:?}").len() < 1_000_000);
        drop(v);
    }).unwrap().join().unwrap();
    // A component kept in a variable, and saves into that variable, are ordinary
    assert!(Ctx::new(&Keep).run(r#"a!localVariables(local!x, local!f: a!textField(saveInto: {local!x, local!f}), local!g: {local!f, a!textField(saveInto: local!g)},
        a!formLayout(contents: {local!f, local!g, a!sectionLayout(contents: local!g)}))"#, &Env::root()).is_ok());
    assert_eq!(run("length(reduce(fn!append, {}, enumerate(2000)))"), Value::Int(2000));
    assert_eq!(run(r#"length(a!forEach(enumerate(5000), a!map(n: fv!item, l: {fv!item, fv!index})))"#), Value::Int(5000));
}

#[test]
fn lookup_cleanwithtrim_urldecode_percentiles_and_updatecdt() {
    for (src, want) in [
        (r#"lookup({"c","b","b"}, "b")"#, "2"), (r#"lookup({"b","c"}, "z")"#, "-1"), (r#"lookup({"b","c"}, "z", 0)"#, "0"), (r#"lookup({10,20,30}, {30,5})"#, "3; -1"),
        ("cleanwithtrim(\"  a\u{7}b   c \")", "ab c"), (r#"urldecode("a%20b+c%2Fd%zz%")"#, "a b c/d%zz%"), (r#"urldecode(urlencode("ä & ü"))"#, "ä & ü"), (r#"urldecode("%+5x%00y")"#, "% 5xy"), ("quartile({1,2,3,4,5}, 1.9)", "2"),
        ("percentile({1,2,3,4}, 0.5)", "2.5"), ("percentile({5}, 1)", "5"), ("quartile({1,2,3,4,5}, 1)", "2"), ("quartile({1,2,3,4,5}, 4)", "5"),
        (r#"updatecdt(a!map(a: 1, b: 2), a!map(b: 3)).b"#, "3"), (r#"updatecdt({a!map(a: 1), a!map(a: 2)}, a!map(a: {7, 8})).a"#, "7; 8"),
    ] { assert_eq!(run(src).to_text(), want, "{src}"); }
    fails("percentile({1,2}, 2)", "fraction from 0 to 1");
    fails("quartile({}, 1)", "at least one number");
}

#[test]
fn regex_text_limits() {
    let env = Env::root();
    let ctx = Ctx::new(&NullHost);
    env.set("ri", "s", Value::text("é".repeat(5_000_001)));
    for name in ["regexmatch", "regexfirstmatch", "regexallmatches", "regexsplit", "regexreplacefirst", "regexreplaceall"] {
        let e = ctx.run(&format!(r#"{name}("z",ri!s,"")"#), &env).unwrap_err();
        assert!(e.message.contains("10,000,000 bytes"), "{name}: {e}");
    }
    env.set("ri", "s", Value::text("é".repeat(2_500_000)));
    assert_eq!(ctx.run(r#"regexreplacefirst("(.+)",ri!s,"$1$1")"#, &env).unwrap().to_text().len(), 10_000_000);
    for expr in [r#"regexreplacefirst("(.+)",ri!s,"$1$1$1")"#, r#"regexreplaceall("a","aab",ri!s)"#] {
        assert!(ctx.run(expr, &env).unwrap_err().message.contains("10,000,000 bytes"));
    }
}

#[test]
fn regex_searches_count_as_work() {
    // Every search may backtrack up to its own cap, so a text with many matches
    // must not multiply that cap without limit.
    let env = Env::root();
    env.set("ri", "s", Value::text("a".repeat(200_000)));
    for name in ["regexallmatches", "regexsplit"] {
        let ctx = Ctx::new(&NullHost);
        let e = ctx.run(&format!(r#"{name}("a",ri!s)"#), &env).unwrap_err();
        assert!(e.message.contains("too much work"), "{name}: {e}");
    }
    let ctx = Ctx::new(&NullHost);
    assert!(ctx.run(r#"regexreplaceall("a",ri!s,"b")"#, &env).unwrap_err().message.contains("too much work"));
    env.set("ri", "s", Value::text("a".repeat(50_000)));
    let ctx = Ctx::new(&NullHost);
    assert_eq!(ctx.run(r#"length(regexallmatches("a",ri!s))"#, &env).unwrap(), Value::Int(50_000));
    assert_eq!(Ctx::new(&NullHost).run(r#"regexreplaceall("a",ri!s,"b")"#, &env).unwrap().to_text(), "b".repeat(50_000));
}

#[test]
fn elapsed_days() {
    assert_eq!(run("date(2026,3,1) - date(2026,2,23)"), Value::Int(6));
    is("if(today() - (today() - 6) > 5, 1, 0)", "1");
    is("todecimal(time(15,30,0) - time(3,30,0))", "0.5");
    is("tointeger(datetime(2026,3,2,22) - datetime(2026,3,1,1))", "1");
    is("hour(time(1,0,0) - time(3,15,0))", "-2");
    is("datetime(2026,3,1) + intervalds(1,30,0) - intervalds(2,0,0) = datetime(2026,2,28,23,30)", "Yes");
    is("time(23,45) + intervalds(0,30,0) = time(0,15)", "Yes");
    is("intervalds(120,0,1) > 5", "Yes");
    is("day(intervalds(-49,0,0))", "-2");
    is("milli(intervalds(0,0,0.375))", "375");
    is("intervalds(0,30,0) + intervalds(23,30,0) = 1", "Yes");
    is("tointeger(-intervalds(46,0,0))", "-1");
    is("todecimal(intervalds(seconds: 0, minutes: 0, hours: 36))", "1.5");
    is("text(intervalds(36,0,0), \"0.00\")", "1.50");
}

#[test]
fn interval_text() {
    is(r#"text(date(2026,3,1) - date(2026,2,23), "d HH:mm:ss")"#, "6 00:00:00");
    is(r#"text(intervalds(26,3,4), "d HH:mm:ss")"#, "1 02:03:04");
    is(r#"text(tointervalds("-1 02:03:04.125"))"#, "-1 02:03:04.125");
    is(r#"tointervalds("12:00:00") = intervalds(12,0,0)"#, "Yes");
    is(r#"minute(tointervalds({"01:23:45", "00:01:00"}))"#, "23; 1");
    is(r#"text(totime(time(15,0,0) - time(3,30,0)), "HH:mm")"#, "11:30");
    fails(r#"tointervalds("1:65:00")"#, "interval");
    fails("intervalds(1e300,0,0)", "interval");
    let v = run("intervalds(0,0,0.001)");
    assert_eq!(Value::from_storage(&v.to_storage()).to_text(), "0 00:00:00.001");
}

#[test]
fn xml_type_defaults_and_fragments() {
    is(r#"toxml(a!pagingInfo(7, 4, a!sortInfo("zone", true)))"#,
        r#"<PagingInfo xmlns="http://www.appian.com/ae/types/2009"><startIndex>7</startIndex><batchSize>4</batchSize><sort><field>zone</field><ascending>true</ascending></sort></PagingInfo>"#);
    is(r#"toxml({3, 5}, true, "pin", "urn:box")"#,
        "<pin xmlns=\"urn:box\">3</pin>\n<pin xmlns=\"urn:box\">5</pin>");
    is("toxml({})", "");
    let env = Env::root();
    env.set("ri", "part", Value::from_json(&serde_json::json!({"$type":"{urn:gear}Cog","$v":{"mark":"<&"}})));
    let xml = |expr| Ctx::new(&NullHost).run(expr, &env).unwrap().to_text();
    assert_eq!(xml("toxml(ri!part)"), r#"<Cog xmlns="urn:gear"><mark>&lt;&amp;</mark></Cog>"#);
    assert_eq!(xml(r#"toxml(ri!part, name:"wheel", namespace:"")"#), "<wheel><mark>&lt;&amp;</mark></wheel>");
    fails(r#"toxml(a!fromJson("{""x/><y"":1}"))"#, "XML name");
    fails(r#"toxml(7, namespace:char(2))"#, "XML");
    fails(r#"toxml(7, name:"n²")"#, "XML name");
    fails(r#"toxml(7, namespace:{1,2})"#, "must be text");
    fails(r#"toxml(7, namespace:"http://www.w3.org/2000/xmlns/")"#, "Reserved");
    fails(r#"toxml(repeat(101, rept("a", 100000)))"#, "10,000,000");
}

#[test]
fn xml_values() {
    is(r#"toxml("a < b & c > d")"#, r#"<string xmlns="http://www.w3.org/2001/XMLSchema">a &lt; b &amp; c &gt; d</string>"#);
    is(r#"a!toXml("a < b & c > d")"#, "<value>a &lt; b &amp; c &gt; d</value>");
    is(r#"toxml(a!map(due: date(2026,3,5), amounts: {1,2.25}), false, "order", "urn:x&y")"#,
        r#"<order xmlns="urn:x&amp;y"><due>2026-03-05</due><amounts><item>1</item><item>2.25</item></amounts></order>"#);
    is(r#"a!toXml(name: "box", format: true, value: {true, null})"#, "<box>\n  <item>true</item>\n  <item></item>\n</box>");
    let env = Env::root();
    env.set("ri", "row", Value::from_json(&serde_json::json!({"$type":"Part","$v":{"label":"A'B\"C"}})));
    assert_eq!(Ctx::new(&NullHost).run("toxml(ri!row)", &env).unwrap().to_text(), "<value><label>A&apos;B&quot;C</label></value>");
    is("toxml(0.00000000001)", r#"<double xmlns="http://www.w3.org/2001/XMLSchema">0.00000000001</double>"#);
    is("a!toXml(0.00000000001)", "<value>0.00000000001</value>");
    fails(r#"toxml(1, false, "a/><b")"#, "XML name");
    fails(r#"toxml(rept("&", 2000000))"#, "10,000,000");
    fails(r#"toxml(char(1))"#, "XML");
}

#[test]
fn limits_and_mixed_sorting() {
    // Years chrono can read but date maths can't carry
    fails(r#"todate("+262142-12-31")"#, "Cannot read");
    fails("workday(date(9999,12,31) + 95000000, 5)", "too far away");
    is("combin(5, 2)", "10");
    is("combin(1, 9000000000000000000)", "0");
    is("combin(9000000000000000000, 2) > 0", "Yes");
    fails("combin(9000000000000000000, 4000000000000000000)", "1,000,000");
    is(r#"joinarray(a!sortList({10, "5", 9, null, "b", "A", 2.5}), ",")"#, ",2.5,9,10,5,A,b");
    // Long mixed lists made the standard sort give up when the order went in circles
    is(r#"length(a!sortList(a!forEach(enumerate(400), if(mod(fv!item, 3) = 0, tostring(mod(fv!item * 37, 101)), mod(fv!item * 53, 97)))))"#, "400");
}

#[test]
fn functions_answer_as_documented() {
    // Lists in, lists out
    is(r#"find({"b", "x"}, {"abc", "pqx"})"#, "2; 3");
    is(r#"search("o", "Octopod", {1, 2})"#, "1; 4");
    is(r#"length(find({}, "abc"))"#, "0");
    is(r#"len("ab", null, "xyz")"#, "2; 0; 3");
    is("date({2031, 2032}, {2, 3}, 5)", "2/5/2031; 3/5/2032");
    is("time({7, 8}, 30)", "7:30 AM; 8:30 AM");
    is(r#"tointeger("5", "6")"#, "5; 6");
    is("fact({3, 4})", "6; 24");
    is("floor(7.7, {2, 0.5})", "6; 7.5");
    // Dates
    is("date(14, 2, 3)", "2/3/2014");
    is("date(71, 2, 3)", "2/3/1971");
    is("date(12000, 1, 1)", "");
    is("datetime(2031, 5, 6, 25, 61, 0)", "5/6/2031 2:01 AM GMT");
    is("datetime(2031, 5, 6, 1, -30, 0)", "5/6/2031 12:30 AM GMT");
    is(r#"todate({"25-12-2031", "04/31/2031", "31-02-2032"})"#, "12/25/2031; 4/30/2031; 2/29/2032");
    fails(r#"todate("45-12-2031")"#, "Cannot read");
    // Lists keep their type
    is(r#"append({1, 2}, "x")"#, "1; 2; ");
    is("append({1, 2}, 3.6)", "1; 2; 4");
    is(r#"append({1, "x"}, 3.6)"#, "1; x; 3.6");
    is(r#"append({"a"}, 5)"#, "a; 5");
    is("append({}, 5.5)", "5.5");
    is("insert({7, 8, 9}, {1, 2}, {1, 3})", "1; 7; 8; 2; 9");
    is("insert({7, 8}, 5, 9)", "7; 8; 5");
    is("insert({7, 8}, 5, 0)", "7; 8; 5");
    is("insert({7, 8}, {5, 6}, 2)", "7; 5; 6; 8");
    is("length({7, null, 8})", "2");
    is(r#"a!update({a!map(n: 1), a!map(n: 2)}, "n", {5, 6}).n"#, "5; 6");
    is(r#"a!update({a!map(n: 1), a!map(n: 2)}, "n", 9).n"#, "9; 9");
    is(r#"a!keys(remove(a!map(x: 1, y: 2, z: 3), {"x", "z"}))"#, "y");
    is("where({false, false}, -1)", "-1");
    is("where({false, true}, -1)", "2");
    // Nulls in lists don't count against and()
    is("and({true, null, true})", "Yes");
    is("and(true, null)", "No");
    is(r#"and(3, "", true)"#, "Yes");
    is(r#"and("", "")"#, "No");
    is("or({null, false})", "No");
    // Numbers
    is("a!round(4.345)", "4.34"); is("a!round(4.355)", "4.36"); is("a!round(-7.5, 0)", "-8"); is("a!roundup(4.321)", "4.33"); is("a!rounddown(4.329)", "4.32");
    is("a!fixed(6543.217, 1)", "6,543.2"); is("a!fixed(6543.217, 1, true)", "6543.2");
    is("length(a!rand(3))", "3");
    is("infinity() - infinity()", ""); is("-infinity()", "-∞"); is("isinfinite({1, infinity()})", "No; Yes"); is("nan()", "");
    is("frequency({4, 9, 10, 31}, {5, 10})", "1; 2; 1");
    is(r#"text(2.999, "0.00")"#, "2.99"); is(r#"text(0.1 + 0.2, "0.00")"#, "0.30"); is(r#"text(-0.004, "0.00")"#, "0.00"); is(r##"text(1234.5, "#,##0.00")"##, "1,234.50");
    is(r#"text(-6.5, "+00.0;-00.0")"#, "-06.5"); is(r#"text(0, "0;-0;none")"#, "none"); is(r#"text(5.9, "0")"#, "5");
    // Text
    is(r#"soundex("Robert")"#, "R163"); is(r#"soundex("Tymczak")"#, "T522"); is(r#"soundex("Li")"#, "L000");
    is(r#"insertkey({"a", "b"}, "<", ">")"#, "<a>; <b>");
    is(r#"extractanswers({"Colour?", "Size?"}, insertquestions({"Colour?", "Size?"}))"#, "; ");
    is(r#"extractanswers({"Colour?", "Size?"}, "1. Colour? Red 2. Size? Big <<<===>>>")"#, "Red; Big");
    is(r#"strip("abc 123")"#, "");
    // Money
    is(r#"a!currency("USD", 1234.5)"#, "$1,234.50"); is(r#"a!currency(isoCode: "USD", value: -1234.5, showSeparators: false, format: "CODE")"#, "-USD 1234.50");
    is(r#"a!currency("JPY", 1234.5)"#, "¥1,235"); is(r#"a!currency("USD", 1234.5, -2)"#, "$1,200"); is(r#"a!currency("EUR", 5, indicatorAlignment: "END")"#, "5.00 €"); is(r#"a!currency("CHF", 5)"#, "CHF 5.00"); is(r#"a!currency("USD", null)"#, "$");
    fails(r#"a!currency("USD", 1, format: "BIG")"#, "format must be one of");
    is("topaginginfo(3, 20).batchSize", "20");
}

#[test]
fn data_set_types() {
    for name in ["union","intersection","difference","symmetricdifference"] {
        fails(&format!(r#"{name}({{4,5}},{{"4"}})"#), "same type");
        fails(&format!("{name}({{4}},{{4.5}})"), "same type");
        fails(&format!(r#"{name}({{touser("lee")}},{{togroup("team")}})"#), "same type");
    }
    fails(r#"union({1},{2},{"3"})"#, "same type");
    is("union({},{4,null,4})", "4; ");
    is("intersection({1,4,5},{4,5},{5})","5");
    is(r#"union({2,"b"},{2,"c"})"#,"2; b; c");
}

#[test]
fn data_number_sections() {
    is(r#"text("-23","0.00;[<0][red](0.00)")"#, r##"<font color="#FF0000">(23.00)</font>"##);
    is(r#"text(23,"0.00;[<0][red](0.00)")"#,"23.00");
    is(r#"text(7,"[blue][>=7]00;0")"#,r##"<font color="#0000FF">07</font>"##);
    is(r#"text(6,"[>=7]00;0")"#,"6");
    is(r#"text(0,"[>0]0;[<0](0);zero")"#,"zero");
    is(r#"text(-4,"[<>-4]00;[=-4]000")"#,"004");
    is(r#"text(1.75,"[<=1.75]0.0;0.00")"#,"1.7");
    is(r#"text(-2,"0;(0);zero")"#,"(2)");
    is(r#"text(-2,"0")"#,"-2");
}

#[test]
fn data_timezone_suffixes() {
    is(r#"todatetime("6/9/2028 10:45 PM EDT")"#,"6/10/2028 2:45 AM GMT");
    is(r#"todatetime("2028-06-09 22:45 PST")"#,"6/10/2028 6:45 AM GMT");
    is(r#"todatetime("2028-06-09T22:45:00 UTC")"#,"6/9/2028 10:45 PM GMT");
    is(r#"todatetime("6/9/2028 10:45 PM GMT+05:30")"#,"6/9/2028 5:15 PM GMT");
    fails(r#"todatetime("6/9/2028 10:45 PM XYZ")"#, "Cannot read");
}

#[test]
fn data_cast_and_list_types() {
    assert_eq!(run(r#"cast(1,"54")"#),Value::Int(54));
    assert_eq!(run(r#"cast(typeNumber:3,value:45)"#),Value::text("45"));
    assert_eq!(run(r#"cast(101,{"54","61"})"#),run("{54,61}"));
    assert_eq!(run(r#"cast(a!listType(typeof(1)), "82")"#),run("{82}"));
    fails("cast(942371,3)", "type number");
    is(r#"typeof({1,null,"two",true})"#,"197");
    is(r#"choose(choice2:"second",key:2,choice1:error("unused"))"#,"second");
    is(r#"typeof({4,{},null},{2,3.4},{"x","y"})"#,"101; 102; 103");
    is(r#"typename(typeof({1,"b"}))"#,"List of Variant");
    is(r#"tostring({4,{},null,"row","",false})"#,"4; ; row; ; No");
    struct Local;
    impl Host for Local { fn zone(&self) -> &str { "America/New_York" } }
    let text = Ctx::new(&Local).run(r#"tostring({"at",datetime(2029,1,7,18),null,4})"#, &Env::root()).unwrap();
    assert_eq!(text.to_text(),"at; 1/7/2029 1:00 PM EST; ; 4");
}

#[test]
fn json_paths_preserve_object_order() {
    is(r#"a!jsonPath("{""z"":5,""a"":8,""m"":2}","$")"#,r#"{"z":5,"a":8,"m":2}"#);
    is(r#"a!jsonPath("{""z"":5,""a"":8,""m"":2}","$.*")"#,"[5,8,2]");
}

#[test]
fn add_working_time() {
    is(r#"a!addDateTime(datetime(2028,6,9,16,30),0,0,0,2,0,0,true,"Default")"#,"6/12/2028 10:30 AM GMT");
    is(r#"a!addDateTime(datetime(2028,6,9,16,30),hours:2,useProcessCalendar:false)"#,"6/9/2028 6:30 PM GMT");
    is(r#"a!addDateTime(datetime(2028,6,9,7),days:1,minutes:45,useProcessCalendar:true)"#,"6/12/2028 9:45 AM GMT");
    fails(r#"a!addDateTime(now(),useProcessCalendar:true,processCalendarName:"Missing")"#,"calendar");
    fails("a!addDateTime(now(),useProcessCalendar:true,days:-1)","nonnegative");
}

#[test]
fn recursive_type_casts_follow_values() {
    struct Tree;
    impl Host for Tree {
        fn name_ref(&self, d: &str, n: &str) -> Option<Value> { (d == "type").then(|| Value::obj("type", n)) }
        fn type_fields(&self, id: &str) -> Vec<(String, String)> {
            if id != "Branch" { return vec![] }
            vec![("n".into(),"Integer".into()), ("next".into(),"Branch".into()), ("twigs".into(),"Branch?list".into())]
        }
    }
    let ctx = Ctx::new(&Tree);
    let run = |s: &str| ctx.run(s, &Env::root());
    for src in [r#"cast(type!Branch,a!map(next:a!map(N:"3"),twigs:{a!map(n:"4")}))"#,
                r#"type!Branch(next:a!map(N:"3"),twigs:{a!map(n:"4")})"#] {
        let tree = run(src).unwrap();
        let next = tree.field("next").unwrap();
        assert!(matches!(next, Value::Typed(..)));
        assert_eq!(next.field("n"), Some(&Value::Int(3)));
        assert_eq!(tree.field("twigs").unwrap().items()[0].field("n"), Some(&Value::Int(4)));
        assert!(matches!(run(&format!("cast(typeof(a!map()),{src})")).unwrap(), Value::Map(_)));
    }
    assert!(run("type!Branch().next").unwrap().is_null());
    assert!(run("type!Branch(other:1)").is_err());
    assert!(run("type!Branch(n:1,N:2)").is_err());
    assert!(run("type!Branch(next:a!map(n:{1,2}))").is_err());
    assert_eq!(run("type!Branch(next:a!map(n:{7})).next.n").unwrap(), Value::Int(7));
}

#[test]
fn calendar_boundaries() {
    for (src, expected) in [
        ("date(2024,2,28)+1", "date(2024,2,29)"),
        ("edate(date(2024,3,31),-1)", "date(2024,2,29)"),
        ("eomonth(date(2024,1,31),-1)", "date(2023,12,31)"),
        ("eomonth(date(2100,1,31),1)", "date(2100,2,28)"),
        ("a!addDateTime(datetime(2024,1,31,23,45),months:1,minutes:30)", "datetime(2024,3,1,0,15)"),
        ("a!addDateTime(datetime(2024,2,29,12),years:1)", "datetime(2025,2,28,12)"),
        ("a!subtractDateTime(datetime(2024,3,31,1),months:1,hours:2)", "datetime(2024,2,28,23)"),
        (r#"local(datetime(2024,2,29,18,20),"Asia/Kathmandu")"#, "datetime(2024,3,1,0,5)"),
        (r#"local(datetime(1985,12,31,18,29),"Asia/Kathmandu")"#, "datetime(1985,12,31,23,59)"),
        (r#"local(datetime(1985,12,31,18,30),"Asia/Kathmandu")"#, "datetime(1986,1,1,0,15)"),
        (r#"gmt(datetime(2024,3,1,0,5),"Asia/Kathmandu")"#, "datetime(2024,2,29,18,20)"),
        (r#"local(datetime(2024,10,5,15,29),"Australia/Lord_Howe")"#, "datetime(2024,10,6,1,59)"),
        (r#"local(datetime(2024,10,5,15,30),"Australia/Lord_Howe")"#, "datetime(2024,10,6,2,30)"),
        (r#"gmt(datetime(2024,4,7,1,45),"Australia/Lord_Howe")"#, "datetime(2024,4,6,14,45)"),
        (r#"local(a!addDateTime(datetime(2024,4,6,14,45),hours:1),"Australia/Lord_Howe")"#, "datetime(2024,4,7,2,15)"),
        (r#"local(a!addDateTime(datetime(2024,10,5,1),days:1),"Australia/Lord_Howe")"#, "datetime(2024,10,6,12)"),
        ("workday(date(2024,3,1),-1,{date(2024,2,29)})", "date(2024,2,28)"),
        ("networkdays(date(2024,3,4),date(2024,2,29),{date(2024,3,1),date(2024,3,1),date(2024,3,2)})", "-2"),
        // 20,000 full weeks from a Monday, then one more weekday.
        ("workday(date(2024,1,1),100001)", "date(2407,4,24)"),
        ("workday(date(2407,4,24),-100001)", "date(2024,1,1)"),
        // 200,000 inclusive Monday-Sunday weeks.
        ("networkdays(date(2000,1,3),date(5833,1,27))", "1000000"),
    ] {
        assert_eq!(run(src), run(expected), "{src}");
    }
    fails(r#"gmt(datetime(2024,10,6,2,15),"Australia/Lord_Howe")"#, "does not exist");
    fails("workday(date(2024,1,1),1000000000)", "range");
    // The last December has no representable January after it.
    let last = chrono::NaiveDate::MAX;
    let months = (chrono::Datelike::year(&last) - 9999) * 12;
    assert_eq!(run(&format!("eomonth(date(9999,12,1),{months})")), Value::Date(last));
}

#[test]
fn working_calendar_in_a_half_hour_gap() {
    struct Island;
    impl Host for Island {
        fn calendar(&self, _: &str) -> Result<std::sync::Arc<calendar::Calendar>> {
            Ok(std::sync::Arc::new(serde_json::from_str(r#"{"days":[7],"start":"02:15:00","end":"17:00:00","holidays":[],"zone":"Australia/Lord_Howe"}"#).unwrap()))
        }
    }
    // Sunday's 02:15 opening is skipped. Moving through the half-hour
    // gap gives 02:45 local, or 15:45 UTC on the previous day.
    for src in ["caladddays(datetime(2024,10,5,12),0)", "caladdhours(datetime(2024,10,5,12),0)",
                "a!addDateTime(datetime(2024,10,5,12),useProcessCalendar:true)"] {
        assert_eq!(Ctx::new(&Island).run(src, &Env::root()).unwrap(), run("datetime(2024,10,5,15,45)"), "{src}");
    }
}
