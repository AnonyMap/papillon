//! Every function gets odd arguments. A wrong answer is for other tests: here nothing may crash or run away.
use papillon_expr::{eval::{Ctx, Env, NullHost}, functions};
use std::{collections::BTreeMap, panic::{catch_unwind, AssertUnwindSafe}, time::Instant};

const ODD: &[&str] = &[
    "null", "\"\"", "\"é🎈 ,;%\\\"", "\"2035-02-30\"", "\"yyyy-MM-dd HH:mm z\"", "true()", "0", "1", "-1", "7", "2147483648", "9223372036854775807",
    "-9223372036854775807", "0.1", "1e308", "-1e308", "1/3", "{}", "{null}", "{1, 2, 3}", "{3, \"b\", null, {}}", "{\"a\", \"\"}", "date(1, 1, 1)",
    "date(9999, 12, 31)", "datetime(2035, 3, 14, 23, 59, 59)", "time(23, 59, 59)", "a!map(a: 1, b: {1, 2})", "{a!map(a: null), a!map(a: \"x\")}",
    "a!pagingInfo(1, -1)", "fn!trim(_)", "touser(\"nobody\")", "now() - today()",
];

#[test]
fn odd_arguments_never_crash() {
    std::panic::set_hook(Box::new(|_| ()));
    let names = functions::names();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::Mutex::new(BTreeMap::<String, String>::new());
    let slow = std::sync::Mutex::new(vec![]);
    std::thread::scope(|s| for _ in 0..4 {
        std::thread::Builder::new().stack_size(papillon_expr::STACK).spawn_scoped(s, || loop {
            let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let run = |src: String, key: &str| {
                let start = Instant::now();
                let r = catch_unwind(AssertUnwindSafe(|| { let _ = Ctx::new(&NullHost).run(&src, &Env::root()).map(|v| v.to_text()); }));
                if r.is_err() { found.lock().unwrap().entry(key.into()).or_insert(src); }
                else if start.elapsed().as_secs() >= 5 { slow.lock().unwrap().push(format!("{src}: {:?}", start.elapsed())) }
            };
            // Operators first, then functions
            if at < ODD.len() {
                for b in ODD { for op in ["+", "-", "*", "/", "^", "&", "=", "<", ">="] { run(format!("({}) {op} ({b})", ODD[at]), op) } }
                continue
            }
            let Some(name) = names.get(at - ODD.len()) else { break };
            run(format!("{name}()"), name);
            for a in ODD { run(format!("{name}({a})"), name); for b in ODD.iter().step_by(3) { run(format!("{name}({a}, {b})"), name); run(format!("{name}({b}, {a})"), name) } }
            // Longer calls take a fixed walk through the combinations, so a failure repeats
            let mut n = at as u64;
            let mut pick = || { n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); ODD[(n >> 33) as usize % ODD.len()] };
            for i in 0..80 { let args: Vec<_> = (0..3 + i % 4).map(|_| pick()).collect(); run(format!("{name}({})", args.join(", ")), name) }
        }).unwrap();
    });
    let _ = std::panic::take_hook();
    let (found, slow) = (found.into_inner().unwrap(), slow.into_inner().unwrap());
    assert!(found.is_empty() && slow.is_empty(), "crashed: {found:#?}\nslow: {slow:#?}");
}
