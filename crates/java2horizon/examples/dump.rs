//! Prints what the analyzer finds in a mod jar. Development aid for rule
//! work; the same data is what `java2horizon analyze --json` reports.
//!
//! ```text
//! cargo run -p java2horizon --example dump -- <mod.jar> [dependency.jar ...]
//! ```

use j2h_core::analysis::Input;
use j2h_core::archive::Limits;
use j2h_core::intake::{self, LoadedMod};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: dump <mod.jar> [dependency.jar ...]");
        std::process::exit(2);
    }
    let limits = Limits::default();
    let mut deps = Vec::new();
    for path in &args[1..] {
        match intake::read_classes(std::path::Path::new(path), limits) {
            Ok(classes) => deps.extend(classes),
            Err(e) => eprintln!("dependency {path}: {e}"),
        }
    }
    let dep_inputs: Vec<Input<'_>> = deps
        .iter()
        .map(|c| Input {
            name: &c.path,
            bytes: &c.bytes,
        })
        .collect();
    let loaded = match LoadedMod::open(std::path::Path::new(&args[0]), limits) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{}: {e}", args[0]);
            std::process::exit(1);
        }
    };
    let analysis = loaded.analyze(&dep_inputs);
    println!("{}", serde_json::to_string_pretty(&loaded.metadata).unwrap());
    println!("resources: {:?}", loaded.resource_counts());
    println!("classes: {}", analysis.classes.len());
    for c in &analysis.classes {
        println!(
            "  {} java={} side={:?} ext_super={:?} kind={:?} entry={:?} ifaces={:?}",
            c.name,
            c.java_major,
            c.side,
            c.external_super,
            c.game_kind.map(|k| k.as_str()),
            c.entrypoints,
            c.game_interfaces
        );
    }
    println!("events:");
    for e in &analysis.events {
        println!(
            "  {} via {:?} in {}.{} {:?} conf={:?} ({})",
            e.event, e.mechanism, e.class, e.method, e.mutates_outcome, e.confidence, e.evidence
        );
    }
    println!("mixins:");
    for m in &analysis.mixins {
        println!("  {} -> {:?} shadows={}", m.class, m.targets, m.shadows);
        for h in &m.handlers {
            println!(
                "    {} {}{} methods={:?} at={:?} cancellable={}",
                h.kind, h.method, h.descriptor, h.target_methods, h.at, h.cancellable
            );
        }
    }
    println!("registrations:");
    for r in &analysis.registrations {
        println!(
            "  {:?} registry={:?} id={:?} value={:?} in {}.{} {:?} ({})",
            r.kind, r.registry, r.id, r.value_class, r.class, r.method, r.confidence, r.evidence
        );
    }
    for (name, list) in [
        ("networking", &analysis.networking),
        ("commands", &analysis.commands),
        ("capabilities", &analysis.capabilities),
        ("attachments", &analysis.attachments),
        ("config", &analysis.config),
        ("reflection", &analysis.reflection),
        ("dynamic", &analysis.dynamic),
    ] {
        println!("{name}:");
        for u in list {
            println!("  {} in {}.{}: {}", u.api, u.class, u.method, u.detail);
        }
    }
    println!("api usage:");
    for (root, usage) in &analysis.api_usage {
        println!(
            "  {root}: {} classes, {} members, side {:?}",
            usage.classes.len(),
            usage.members.len(),
            usage.side
        );
    }
    println!("class dependencies:");
    for (class, deps) in &analysis.class_dependencies {
        println!("  {class}: {deps:?}");
    }
    println!("call graph edges: {}", analysis.call_graph.len());
    for e in &analysis.call_graph {
        println!("  {}.{} -> {}.{}", e.from_class, e.from_method, e.to_class, e.to_method);
    }
    println!("unresolved classes: {:?}", analysis.unresolved_classes);
    println!("uncertainties:");
    for u in &analysis.uncertainties {
        println!("  [{}] {}: {}", u.kind, u.subject, u.message);
    }
}
