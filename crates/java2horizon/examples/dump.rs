//! Prints everything the analyzer finds in a mod jar. Development aid for
//! rule work; `java2horizon inspect` is the short form and
//! `java2horizon analyze` writes the same data as JSON.
//!
//! ```text
//! cargo run -p java2horizon --example dump -- <mod.jar> [dependency.jar ...]
//! ```
//!
//! With `J2H_DUMP_CALLS` set, every call site is printed with what the
//! abstract interpreter knew of its receiver and arguments.

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: dump <mod.jar> [dependency.jar ...]");
        std::process::exit(2);
    }
    let deps: Vec<PathBuf> = args[1..].iter().map(PathBuf::from).collect();
    match java2horizon::pipeline::analyze(std::path::Path::new(&args[0]), &deps) {
        Ok(analyzed) => print!(
            "{}",
            java2horizon::render::debug(&analyzed, std::env::var_os("J2H_DUMP_CALLS").is_some())
        ),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
