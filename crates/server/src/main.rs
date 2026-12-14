#[cfg(not(target_arch = "wasm32"))]
fn main() { if let Err(e) = papillon_server::run() { eprintln!("papillon: {e:#}"); std::process::exit(1) } }
#[cfg(target_arch = "wasm32")]
fn main() {}
