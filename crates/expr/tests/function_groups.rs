//! Public function index, Appian 26.12, seven groups. Run via the parser
//! so keyword handling, lazy arguments and list shapes count too.
use papillon_expr::{eval::{Ctx, Env, NullHost}, Value};

fn eval(s: &str) -> papillon_expr::Result<Value> {
    Ctx::new(&NullHost).run(s, &Env::root())
}

// Each row has one independently chosen result. Substitute the six
// boundary inputs in the same argument position below. A second list,
// where applicable, is deliberately shorter. For functions without inputs
// these are extra-argument probes only.
// Last column, in order: null, empty list, map, list of three, negative,
// huge. ? leaves the result open (including unreported coercions, extra
// arguments, precision/overflow and out-of-domain math). ! requires an
// error, = preserves the input, [] an empty list, L a three-element list.
// The public integer signatures of factdouble and multinomial do not
// specify fractional coercion. Keep the truncation tests in language.rs.
// Other entries check displayed values with semicolons between items.
const CASES: &[(&str, &str, &str, &str)] = &[
    // Array
    ("a!flatten(@)", "{4,null,6}", "4; ; 6", "[] [] ? = -3 9223372036854775807"),
    ("a!update({6,8},@,7)", "2", "6; 7", "6;8 6;8 ? ? ? ?"),
    ("append(@,{5,6})", "{}", "5; 6", "? 5;6 ? 3;1;2;5;6 ? ?"),
    ("index({3,9},@,8)", "99", "8", "8 ? ? 8;3;9 8 8"),
    ("insert({3,7},@,{1,2,3})", "{4,5}", "4; 3; 5; 7; ", "? ? ? 3;3;1;7;2 -3;3;-3;7;-3 ?"),
    ("joinarray(@,\"/\")", "{4,-6}", "4/-6", "? ? ? 3/1/2 -3 9223372036854775807"),
    ("ldrop({9,7},@)", "2000000", "", "? ? ? ? ! []"),
    ("length(@)", "{null,9,null}", "1", "0 0 ? 3 1 1"),
    ("lookup({4,8},@,\"miss\")", "6", "", "? [] ? null;null;null null null"),
    ("rdrop({3,5},@)", "0", "3; 5", "? ? ? ? ! []"),
    ("remove({9,3},@)", "{}", "9; 3", "9;3 9;3 ? [] ! 9;3"),
    ("reverse(@)", "{-7,1}", "1; -7", "? [] ? 2;1;3 ? ?"),
    ("updatearray({7,8},@,9)", "null", "7; 8", "7;8 7;8 ! 9;9;9 ! !"),
    ("where(@,7)", "null", "7", "7 7 ? ? ? ?"),
    ("wherecontains(@,{7,3})", "{3,6,7}", "1; 2", "[] [] ? 2 [] []"),
    ("contains({3,5},@)", "-3", "No", "No Yes ? No No No"),
    ("difference(@,{4,5})", "{-3,4,7}", "-3; 7", "? [] ? = ? ?"),
    ("intersection(@,{4,5})", "{-3,4,7}", "4", "? [] ? [] ? ?"),
    ("symmetricdifference(@,{4,5})", "{4,8,9}", "8; 9; 5", "? ? ? 3;1;2;4;5 ? ?"),
    ("union(@,{4,5})", "{4,9,9}", "4; 9; 5", "? 4;5 ? 3;1;2;4;5 ? ?"),
    // Looping
    ("a!forEach(items:@,expression:fv!item+1)", "{}", "", "[] [] ? 4;2;3 ? ?"),
    ("all(fn!isnull,@)", "{}", "Yes", "Yes Yes ? No ? ?"),
    ("any(fn!isnull,@)", "null", "No", "No No ? No ? ?"),
    ("apply(fn!abs,@)", "{-5,7}", "5; 7", "? [] ? = ? ?"),
    ("filter(fn!isnull,@)", "{}", "", "? [] ? [] ? ?"),
    ("merge(@,{6,7})", "{8,9,1}", "8; 6; 9; 7; 1; ", "? ? ? L ? ?"),
    ("none(fn!isnull,@)", "null", "Yes", "Yes Yes ? Yes ? ?"),
    ("reduce(fn!sum,8,@)", "{}", "8", "? 8 ? 14 ? ?"),
    ("reject(fn!isnull,@)", "{-5,null,1}", "-5; 1", "? [] ? = ? ?"),
    // Conversion
    ("cast(1,@)", "\"-23\"", "-23", "? ? ? ? -3 ?"),
    ("a!toDecimal(@)", "-8", "-8", "? [] ? L -3 ?"),
    ("displayvalue(@,{7,8},{11,12},15)", "-8", "15", "15 15 ? 15;15;15 15 15"),
    ("internalize(externalize(@),0)", "{-4,9}", "-4; 9", "= = = = = ="),
    ("internalize(@,9)", "\"bad\"", "9", "? ? ? ? 9 9"),
    ("toboolean(@)", "{-1,0,3}", "Yes; No; Yes", "null [] ? Yes;Yes;Yes Yes Yes"),
    ("tocommunity(@)", "7", "7", "? [] ? L ? ?"),
    ("todate(@)", "date(2028,3,4)", "3/4/2028", "? [] ? L ? ?"),
    ("todatetime(@)", "date(2028,3,4)", "3/4/2028 12:00 AM GMT", "? [] ? L ? ?"),
    ("todocument(@)", "37", "37", "? [] ? L ? ?"),
    ("toemailaddress(@)", "\"qa@example.test\"", "qa@example.test", "? [] ? ? ? ?"),
    ("toemailrecipient(@)", "\"qa@example.test\"", "qa@example.test", "? ? ? ? ? ?"),
    ("tofolder(@)", "31", "31", "? [] ? L ? ?"),
    ("tointeger(@)", "-7.7", "-8", "? [] ? = -3 !"),
    ("tointeger(tointervalds(@))", "-2", "-2", "? [] ? = -3 ?"),
    ("toknowledgecenter(@)", "42", "42", "? [] ? L ? ?"),
    ("tostring(@)", "{3,-1}", "3; -1", "null ? ? 3;1;2 -3 ?"),
    ("totime(@)", "time(14,17,0)", "2:17 PM", "? [] ? L ? ?"),
    ("touniformstring(@)", "{3,-1}", "3; -1", "? [] ? L -3 ?"),
    // Statistical
    ("avedev(@)", "{-2,6}", "4", "? ? ? ? 0 ?"),
    ("average(@)", "{-2,6}", "2", "? ? ? 2 -3 ?"),
    ("count(@)", "{null,3,null}", "3", "0 0 1 3 1 1"),
    ("frequency(@,{0,4})", "{-2,4,6}", "1; 1; 1", "? ? ? 0;3;0 ? ?"),
    ("gcd(@,18)", "12", "6", "? ? ? 1 ! ?"),
    ("geomean(@)", "{9,16}", "12", "? ? ? ? ? ?"),
    ("harmean(@)", "{3,6}", "4", "? ? ? ? ? ?"),
    ("lcm(@,12)", "8", "24", "? ? ? 12 ! ?"),
    ("max(@)", "{-7,-2}", "-2", "? ? ? 3 -3 ="),
    ("median(@)", "{-8,1,7,9}", "4", "? ? ? 2 -3 ?"),
    ("min(@)", "{-7,-2}", "-7", "? ? ? 1 -3 ="),
    ("mode(@)", "{-7,-2,-7}", "-7", "? ? ? ? ? ?"),
    ("rank(@,{8,4,-3},1)", "-3", "1", "? ? ? ? 1 ?"),
    ("stdev(@)", "{-3,0,3}", "3", "? ? ? 1 ? ?"),
    ("stdevp(@)", "{-4,6}", "5", "? ? ? ? 0 ?"),
    ("var(@)", "{-3,0,3}", "9", "? ? ? 1 ? ?"),
    ("varp(@)", "{-4,6}", "25", "? ? ? ? 0 ?"),
    // Mathematical
    ("abs(@)", "-7", "7", "? [] ? = 3 ="),
    ("ceiling(@,2)", "7", "8", "? ? ? 4;2;2 -2 ?"),
    ("combin(@,2)", "7", "21", "? ? ? ? ? ?"),
    ("a!distanceBetween(@,0,0,0)", "0", "0", "? ? ? ? ? !"),
    ("round(e(@),3)", "", "2.718", "? ? ? ? ? ?"),
    ("enumerate(@)", "3", "0; 1; 2", "? ? ? ? ? ?"),
    ("even(@)", "-3", "-4", "? ? ? ? -4 ?"),
    ("exp(@)", "0", "1", "? ? ? ? ? ?"),
    ("fact(@)", "0", "1", "? ? ? ? ! !"),
    ("factdouble(@)", "7", "105", "? ? ? ? ! !"),
    ("floor(@,2)", "7", "6", "? ? ? 2;0;2 -4 ?"),
    ("int(@)", "-1.2", "-2", "? ? ? ? -3 ?"),
    ("ln(@)", "1", "0", "? ? ? ? ? ?"),
    ("log(@,2)", "8", "3", "? ? ? ? ? ?"),
    ("mod(@,3)", "11", "2", "? ? ? ? 0 ?"),
    ("mround(@,3)", "11", "12", "? ? ? ? -3 ?"),
    ("multinomial(@)", "{2,3}", "10", "? ? ? 60 ? ?"),
    ("odd(@)", "-4", "-5", "? ? ? ? -3 ?"),
    ("round(pi(@),3)", "", "3.142", "? ? ? ? ? ?"),
    ("a!power(@,3)", "-4", "-64", "? ? ? ? -27 ?"),
    ("product(@)", "{-3,8}", "-24", "? ? ? 6 -3 ?"),
    ("quotient(@,3)", "-8", "-2", "? ? ? ? -1 ?"),
    ("count(a!rand(@))", "4", "4", "? ? ? ? ? !"),
    ("a!round(@,0)", "-4.5", "-4", "? ? ? ? -3 ?"),
    ("a!rounddown(@,0)", "-8.7", "-8", "? ? ? ? -3 ?"),
    ("a!roundup(@,0)", "-8.1", "-9", "? ? ? ? -3 ?"),
    ("sign(@)", "-999999999", "-1", "? ? ? ? -1 1"),
    ("sqrt(@)", "81", "9", "? ? ? ? ? ?"),
    ("sqrtpi(@)", "0", "0", "? ? ? ? ? ?"),
    ("sum(@)", "{-7,4}", "-3", "? ? ? 6 -3 ?"),
    ("sumsq(@)", "{-7,4}", "65", "? ? ? 14 9 ?"),
    ("trunc(@,1)", "-4.27", "-4.2", "? ? ? ? -3 ?"),
    // Logical
    ("and(@,true)", "{true,null}", "Yes", "No ? ? Yes Yes Yes"),
    ("choose(@,4,7)", "2", "7", "! ! ? ! ! !"),
    ("false(@)", "", "No", "? ? ? ? ? ?"),
    ("if(@,{7,8},{2,3})", "{true,false,true}", "7; 2; 8", "2;3 [] ? ? ? ?"),
    ("a!match(value:@,equals:3,then:6,default:8)", "-1", "8", "8 ? ? ? 8 8"),
    ("not(@)", "{false,true}", "Yes; No", "? ? ? ? ? ?"),
    ("or(@,false)", "{null,false}", "No", "No ? ? Yes Yes Yes"),
    ("true(@)", "", "Yes", "? ? ? ? ? ?"),
    // Informational
    ("a!automationId(@)", "\"AI AGENT\"", "6", "? ? ? ? ? ?"),
    ("a!automationType(@)", "{6,1}", "AI AGENT; NONE", "? ? ? AI;NONE;RPA ? ?"),
    ("a!defaultValue(@,41)", "{}", "41", "41 41 = = = ="),
    ("a!keys(@)", "a!map(foo:8)", "foo", "? ? bad ! ! !"),
    ("a!listType(@)", "typeof(7)", "101", "? ? ? ? ? ?"),
    ("error(@)", "\"unavailable\"", "ERROR", "! ! ! ! ! !"),
    ("isinfinite(infinity(@))", "", "Yes", "? ? ? ? ? ?"),
    ("isinfinite(@)", "-7", "No", "? ? ? No;No;No No Yes"),
    ("isnegativeinfinity(@)", "-infinity()", "Yes", "? ? ? No;No;No No No"),
    ("a!isNotNullOrEmpty(@)", "{}", "No", "No No Yes Yes Yes Yes"),
    ("isnull(@)", "null", "Yes", "Yes No No ? No No"),
    ("a!isNullOrEmpty(@)", "{}", "Yes", "Yes Yes No No No No"),
    ("ispositiveinfinity(@)", "infinity()", "Yes", "? ? ? No;No;No No Yes"),
    ("isnull(nan(@))", "", "Yes", "? ? ? ? ? ?"),
    ("isnull(null(@))", "", "Yes", "? ? ? ? ? ?"),
    ("runtimetypeof(@)", "-4", "1", "? ? ? 101 1 ?"),
    ("isnull(a!submittedOfflineTaskIds(@))", "", "Yes", "? ? ? ? ? ?"),
    ("typename(@)", "3", "Text", "? ? ? ? ? ?"),
    ("typeof(@)", "-4", "1", "? ? ? 101 1 ?"),
];

#[test]
fn public_function_results() {
    let mut failures = vec![];
    for &(template, input, expected, _) in CASES {
        let src = template.replace('@', input);
        match eval(&src) {
            Ok(v) if v.to_text() == expected => (),
            Err(e) if expected == "ERROR" && e.message.contains("unavailable") => (),
            other => failures.push(format!("{src} expected {expected:?}, got {other:?}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn boundary_inputs() {
    let inputs = ["null", "{}", "a!map(bad:1)", "{3,1,2}", "-3", "9223372036854775807"];
    let mut failures = vec![];
    for &(template, _, _, cases) in CASES {
        assert_eq!(cases.split_whitespace().count(), inputs.len(), "{template}");
        for (input, want) in inputs.into_iter().zip(cases.split_whitespace()) {
            let src = template.replace('@', input);
            let result = eval(&src);
            match &result {
                Ok(v) => v.check_nesting().unwrap(),
                Err(e) => assert!(!e.message.is_empty() || src.starts_with("error("), "{src}"),
            }
            let ok = match (want, &result) {
                ("?", _) | ("!", Err(_)) => true,
                ("!", Ok(_)) | (_, Err(_)) => false,
                ("=", Ok(v)) => *v == eval(input).unwrap(),
                ("null;null;null", Ok(v)) => matches!(v, Value::List(l) if l.len() == 3 && l.iter().all(Value::is_null)),
                ("null", Ok(v)) => v.is_null(),
                ("[]", Ok(v)) => matches!(v, Value::List(l) if l.is_empty()),
                ("L", Ok(v)) => matches!(v, Value::List(l) if l.len() == 3),
                (_, Ok(v)) => v.to_text().replace("; ", ";") == want,
            };
            if !ok { failures.push(format!("{src} expected {want}, got {result:?}")); }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn rejected_arguments() {
    for src in [
        r#"a!update({7,8},2,"bad")"#, "a!update(6,1,4)",
        "externalize(repeat(1001,rept(\"s\",10001)))",
        r#"a!toDecimal(2,"bad")"#, "isnull()", "ldrop({5},-2)", "rdrop({2},-5)", "remove({4},0)",
        r#"union({8},{"8"})"#, r#"intersection({8},{"8"})"#,
        r#"symmetricdifference({8},{"8"})"#, "updatearray(3,1,2)", "updatearray({6,7},-1,9)", "updatearray({6,7},{1,2},{9})",
        "updatearray({6,7},\"x\",3)",
        "a!keys({7})", "a!keys(-1)",
        "tointeger(2147483648)", "tointeger(-2147483648)", "fact(171)", "fact(-2)",
        "factdouble(301)", "gcd(-1,7)", "lcm(4,-1)", "a!rand(1000001)",
        "a!distanceBetween(-91,0,0,0)", "a!distanceBetween(0,181,0,0)",
        "choose({1},7)", "choose(null,4)", "choose(-1,9)",
    ] {
        assert!(eval(src).is_err(), "{src}");
    }
}

#[test]
fn lists_and_short_circuits() {
    for (src, expected) in [
        ("isinfinite({-2147483647,7}, {}, 2147483647)", "{true,false,true}"),
        ("isnegativeinfinity(-2147483646,-2147483648,2147483647)", "{false,true,false}"),
        ("ispositiveinfinity(-2147483647,2147483646,2147483648)", "{false,false,true}"),
        ("ispositiveinfinity(a!forEach({2,3},enumerate(fv!item)))", "{false,false,false,false,false}"),
        ("a!defaultValue({null,null},7)", "{null,null}"),
        (r#"a!defaultValue(null,"",{})"#, "{}"),
        (r#"a!defaultValue(null,"")"#, r#""""#),
        (r#"a!defaultValue({"",""},1)"#, r#"{"",""}"#),
        ("a!defaultValue(a!forEach({2,1},enumerate(fv!item)),31)", "{0,1,0}"),
        ("updatearray({},{3,5},8)", "{null,null,8,null,8}"),
        ("contains({null,6},null)", "true"),
        (r#"wherecontains(null,{"dry","",null})"#, "{2,3}"),
        ("and({})", "true"), ("or({})", "false"),
        ("totime(0.625)", "time(15,0,0)"),
        ("totime(7200000,-8)", "{time(0,0,0),time(0,0,0)}"),
        ("todate(-3)", "date(2034,12,29)"),
        (r#"todate("26-04-2027")"#, "date(2027,4,26)"),
        (r#"todatetime("26-04-2027")"#, "datetime(2027,4,26,0,0,0)"),
        (r#"a!toDecimal("9,123.5","FLOATING")"#, "9123.5"),
        ("log(base:2,number:16)", "log(16,2)"),
        ("quotient(denominator:3,numerator:-11)", "-3"),
        ("floor(significance:4,number:15)", "floor(15,4)"),
        ("combin(m:2,n:9)", "combin(9,2)"),
        ("sum(addend:{3,4,5})", "12"),
        ("trunc(numberOfDecimals:1,value:7.57)", "trunc(7.57,1)"),
        ("tofolder(3,7)", "{tofolder(3),tofolder(7)}"),
        ("todocument(5,4)", "{todocument(5),todocument(4)}"),
        ("tocommunity(2,8)", "{tocommunity(2),tocommunity(8)}"),
        ("toknowledgecenter(7,6)", "{toknowledgecenter(7),toknowledgecenter(6)}"),
        ("touniformstring(-3,5)", r#"{"-3","5"}"#),
        ("tointervalds(5,8)", "{tointervalds(5),tointervalds(8)}"),
        (r#"toemailaddress("a@example.test","b@example.test")"#, r#"{"a@example.test","b@example.test"}"#),
        ("count(merge({2,9},{4,1,3}))", "3"),
        ("index(merge({2,9},{4,1,3}),3,null)", "{null,3}"),
        ("apply(fn!sum,merge({2,9},{4,1,3}))", "{6,10,3}"),
        ("length(a!forEach({2,3},enumerate(fv!item)))", "2"),
        ("a!flatten(a!forEach({2,3},enumerate(fv!item)))", "{0,1,0,1,2}"),
        (r#"a!update({"a","b"},2,4)"#, r#"{"a","4"}"#),
        (r#"a!update({5,6},2,"18")"#, "{5,18}"),
        (r#"or({"",""})"#, "true"),
        (r#"and({"",""})"#, "false"),
        (r#"joinarray({"",""},",")"#, "null"),
        ("tostring(null)", "null"),
        ("displayvalue(8,{5,6,7,8},{11,12},0)", "12"),
        ("if({true},{11,13},0)", "{11,13}"),
        ("if({true,false,true},{3,4,5},{7,8,9})", "{3,8,5}"),
        ("if({},1/0,9)", "{}"),
        ("not(false,{true,false})", "{true,false,true}"),
        ("not(null)", "true"), ("not({true,null})", "{false,true}"),
        (r#"not(contains({"done","archived"},null))"#, "true"),
        (r#"contains({1,2},"2")"#, "true"),
        (r#"contains({"7","8"},9)"#, "false"),
        ("contains({1,2},2.0)", "true"), ("contains({null},{})", "true"),
        ("and(false,1/0)", "false"), ("or(true,1/0)", "true"),
        ("all(fn!not,{true,null})", "false"), ("any(fn!not,{false,null})", "true"),
        ("none(fn!not,{false,null})", "false"),
        ("insert({5,6},{7,8},{1,2,3})", "{7,5,8,6,null}"),
        ("updatearray({6,7},{1,2},null)", "{null,null}"),
        ("updatearray({6,7},{},{})", "{6,7}"),
        ("lookup({4},9,\"bad\")", "null"),
        ("lookup({4},9,\"12\")", "12"),
        ("a!automationType(a!automationId({\"RPA\",\"AI AGENT\"}))", "{\"RPA\",\"AI AGENT\"}"),
        ("internalize(externalize({date(2027,1,2),touser(\"lee\"),null}))", "{date(2027,1,2),touser(\"lee\"),null}"),
        ("internalize(\"papillon:1:invalid\", -5)", "-5"),
    ] {
        assert_eq!(eval(src).unwrap(), eval(expected).unwrap(), "{src}");
    }
}
