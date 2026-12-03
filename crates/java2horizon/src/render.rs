//! What `java2horizon inspect` prints, the long form the `dump` example
//! uses while rules are being written, and what `check-carry` prints.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use j2h_core::analysis::{Analysis, RegistrationKind};
use j2h_core::carry::{CarryCheck, CarryStatus, EventsCheck, FeatureCarry};
use j2h_core::intake::LoadedMod;
use j2h_core::ir::JavaHorizonIr;

use crate::pipeline::Analyzed;

/// `net/minecraft/world/level/block/Block` as a Java name.
fn dotted(internal: &str) -> String {
    internal.replace('/', ".")
}

/// The last segment of an internal name.
fn short(internal: &str) -> &str {
    internal.rsplit('/').next().unwrap_or(internal)
}

fn counts(map: &BTreeMap<String, usize>) -> String {
    if map.is_empty() {
        return "none".to_owned();
    }
    map.iter()
        .map(|(name, count)| format!("{name} {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn side_counts(analysis: &Analysis) -> String {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for class in &analysis.classes {
        *counts.entry(format!("{:?}", class.side)).or_default() += 1;
    }
    counts
        .iter()
        .map(|(side, count)| format!("{side} {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The short, human-readable view of an analyzed mod.
pub fn summary(a: &Analyzed) -> String {
    let mut out = String::new();
    let metadata = &a.loaded.metadata;
    let id = if metadata.id.is_empty() {
        "(no id)"
    } else {
        metadata.id.as_str()
    };
    let version = metadata.version.as_deref().unwrap_or("?");
    let _ = writeln!(out, "{id} {version} ({} loader)", metadata.loader.as_str());
    if let Some(minecraft) = &metadata.minecraft {
        let _ = writeln!(out, "  minecraft   {minecraft}");
    }
    let _ = writeln!(
        out,
        "  source      {} ({} bytes, sha256 {}...)",
        a.source.file,
        a.source.size,
        &a.source.sha256[..12]
    );
    let _ = writeln!(
        out,
        "  resources   {}",
        counts(
            &a.loaded
                .resource_counts()
                .into_iter()
                .map(|(kind, count)| (kind.to_owned(), count))
                .collect()
        )
    );
    let _ = writeln!(
        out,
        "  classes     {} ({})",
        a.analysis.classes.len(),
        side_counts(&a.analysis)
    );

    // Three kinds of registration: an entry in a registry, the deferred
    // register a mod creates before adding entries to it, and the `new` of a
    // class that extends a game class.
    let entries: Vec<_> = a
        .analysis
        .registrations
        .iter()
        .filter(|r| {
            matches!(
                r.kind,
                RegistrationKind::RegistryRegister | RegistrationKind::DeferredRegisterEntry
            )
        })
        .collect();
    let _ = writeln!(out, "  registered  {}", entries.len());
    for r in entries {
        let value = r
            .value_class
            .as_deref()
            .map(dotted)
            .or_else(|| r.value_field.clone())
            .unwrap_or_else(|| "?".to_owned());
        let _ = writeln!(
            out,
            "              {} {} -> {value}",
            r.registry.as_deref().unwrap_or("?"),
            r.id.as_deref().unwrap_or("(no id)")
        );
    }
    let deferred: Vec<_> = a
        .analysis
        .registrations
        .iter()
        .filter(|r| r.kind == RegistrationKind::DeferredRegister)
        .collect();
    if !deferred.is_empty() {
        let _ = writeln!(out, "  deferred    {}", deferred.len());
        for r in deferred {
            let _ = writeln!(
                out,
                "              {} for mod {}",
                r.registry.as_deref().unwrap_or("?"),
                r.id.as_deref().unwrap_or("?")
            );
        }
    }
    let instantiations: Vec<_> = a
        .analysis
        .registrations
        .iter()
        .filter(|r| r.kind == RegistrationKind::GameObject)
        .collect();
    if !instantiations.is_empty() {
        let _ = writeln!(out, "  instantiates {}", instantiations.len());
        for r in instantiations {
            let _ = writeln!(
                out,
                "              {}",
                r.value_class.as_deref().map(dotted).unwrap_or_else(|| "?".to_owned())
            );
        }
    }

    let _ = writeln!(out, "  events      {}", a.analysis.events.len());
    for e in &a.analysis.events {
        let _ = writeln!(
            out,
            "              {} <- {}.{}{}",
            dotted(&e.event),
            short(&e.class),
            e.method,
            if e.mutates_outcome {
                " (cancels or replaces the result)"
            } else {
                ""
            }
        );
    }

    let _ = writeln!(out, "  mixins      {}", a.analysis.mixins.len());
    for m in &a.analysis.mixins {
        let _ = writeln!(
            out,
            "              {} -> {} ({} handlers, {} shadows)",
            dotted(&m.class),
            m.targets.iter().map(|t| dotted(t)).collect::<Vec<_>>().join(", "),
            m.handlers.len(),
            m.shadows
        );
    }

    let _ = writeln!(
        out,
        "  features    {}: {}",
        a.ir.totals.features,
        counts(&a.ir.totals.by_route)
    );
    let _ = writeln!(out, "              {}", counts(&a.ir.totals.by_kind));

    let open = a.analysis.uncertainties.len()
        + a.analysis.unresolved_classes.len()
        + metadata.warnings.len();
    let _ = writeln!(out, "  open        {open}");
    for u in &a.analysis.uncertainties {
        let _ = writeln!(out, "              {}: {}", u.kind, u.message);
    }
    for class in &a.analysis.unresolved_classes {
        let _ = writeln!(
            out,
            "              unresolved class {} (not in the jar or the dependencies given)",
            dotted(class)
        );
    }
    for warning in &metadata.warnings {
        let _ = writeln!(out, "              metadata: {warning}");
    }
    out
}

/// Everything the analyzer found, in the order the rules produce it.
pub fn debug(a: &Analyzed, calls: bool) -> String {
    let mut out = String::new();
    let loaded: &LoadedMod = &a.loaded;
    let analysis: &Analysis = &a.analysis;
    let ir: &JavaHorizonIr = &a.ir;
    let _ = writeln!(
        out,
        "{}",
        serde_json::to_string_pretty(&loaded.metadata).unwrap_or_default()
    );
    let _ = writeln!(
        out,
        "ir totals: {}",
        serde_json::to_string(&ir.totals).unwrap_or_default()
    );
    for f in &ir.features {
        let _ = writeln!(
            out,
            "  [{}] {} ({}/{}) side={:?} route={} deps={:?}",
            f.category.as_str(),
            f.id,
            f.kind.as_str(),
            f.confidence as u8,
            f.side,
            f.proposed_route.as_str(),
            f.depends_on
        );
    }
    let _ = writeln!(out, "resources: {:?}", loaded.resource_counts());
    let _ = writeln!(out, "classes: {}", analysis.classes.len());
    for c in &analysis.classes {
        let _ = writeln!(
            out,
            "  {} java={} side={:?} ext_super={:?} kind={:?} entry={:?} ifaces={:?}",
            c.name,
            c.java_major,
            c.side,
            c.external_super,
            c.game_kind.map(|k| k.as_str()),
            c.entrypoints,
            c.game_interfaces
        );
        if !c.overrides.is_empty() {
            let _ = writeln!(out, "      overrides: {:?}", c.overrides);
        }
    }
    let _ = writeln!(out, "events:");
    for e in &analysis.events {
        let _ = writeln!(
            out,
            "  {} via {:?} in {}.{} {:?} conf={:?} ({})",
            e.event, e.mechanism, e.class, e.method, e.mutates_outcome, e.confidence, e.evidence
        );
    }
    let _ = writeln!(out, "mixins:");
    for m in &analysis.mixins {
        let _ = writeln!(
            out,
            "  {} -> {:?} shadows={}",
            m.class, m.targets, m.shadows
        );
        for h in &m.handlers {
            let _ = writeln!(
                out,
                "    {} {}{} methods={:?} at={:?} cancellable={}",
                h.kind, h.method, h.descriptor, h.target_methods, h.at, h.cancellable
            );
        }
    }
    let _ = writeln!(out, "registrations:");
    for r in &analysis.registrations {
        let _ = writeln!(
            out,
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
        let _ = writeln!(out, "{name}:");
        for u in list {
            let _ = writeln!(out, "  {} in {}.{}: {}", u.api, u.class, u.method, u.detail);
        }
    }
    let _ = writeln!(out, "api usage:");
    for (root, usage) in &analysis.api_usage {
        let _ = writeln!(
            out,
            "  {root}: {} classes, {} members, side {:?}",
            usage.classes.len(),
            usage.members.len(),
            usage.side
        );
    }
    let _ = writeln!(out, "class dependencies:");
    for (class, deps) in &analysis.class_dependencies {
        let _ = writeln!(out, "  {class}: {deps:?}");
    }
    if calls {
        for c in &analysis.classes {
            for m in &c.methods {
                let _ = writeln!(out, "method {}.{}{}", c.name, m.name, m.descriptor);
                for call in &m.calls {
                    let _ = writeln!(
                        out,
                        "  @{} {}.{}{} recv={:?} args={:?}",
                        call.offset, call.owner, call.name, call.descriptor, call.receiver, call.args
                    );
                }
            }
        }
    }
    let _ = writeln!(out, "call graph edges: {}", analysis.call_graph.len());
    for e in &analysis.call_graph {
        let _ = writeln!(
            out,
            "  {}.{} -> {}.{}{}",
            e.from_class,
            e.from_method,
            e.to_class,
            e.to_method,
            if e.dynamic { " (dynamic)" } else { "" }
        );
    }
    let _ = writeln!(
        out,
        "unresolved classes: {:?}",
        analysis.unresolved_classes
    );
    let _ = writeln!(out, "uncertainties:");
    for u in &analysis.uncertainties {
        let _ = writeln!(out, "  [{}] {}: {}", u.kind, u.subject, u.message);
    }
    out
}

/// The statuses in the order they are printed, with what they are called.
const CARRY_STATUSES: [(CarryStatus, &str); 8] = [
    (CarryStatus::Carried, "carried"),
    (CarryStatus::Declared, "declared"),
    (CarryStatus::Implied, "implied"),
    (CarryStatus::Kept, "kept as it was"),
    (CarryStatus::LeftOut, "left out"),
    (CarryStatus::CodeOnly, "only in code"),
    (CarryStatus::Missing, "missing"),
    (CarryStatus::Refused, "not carried"),
];

fn with_reason(out: &mut String, title: &str, features: &[&FeatureCarry]) {
    if features.is_empty() {
        return;
    }
    let _ = writeln!(out, "  {title}:");
    for feature in features {
        let _ = writeln!(
            out,
            "    {}: {}",
            feature.id,
            feature.reason.as_deref().unwrap_or("no reason given")
        );
    }
}

/// What `java2horizon check-carry` prints for the porter's result.
pub fn carry(check: &CarryCheck) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{}: {} content features against the porter's result",
        check.mod_id, check.totals.features
    );
    if let Some(porter) = &check.porter {
        let _ = writeln!(
            out,
            "  porter: {}{}",
            porter.verdict,
            if porter.summary.is_empty() {
                String::new()
            } else {
                format!(": {}", porter.summary)
            }
        );
    }
    let counts: Vec<String> = CARRY_STATUSES
        .iter()
        .map(|(status, label)| {
            let count = check.totals.by_status.get(status.as_str()).copied().unwrap_or(0);
            format!("{label} {count}")
        })
        .collect();
    let _ = writeln!(out, "  {}", counts.join(", "));
    for (status, label) in CARRY_STATUSES {
        if !matches!(
            status,
            CarryStatus::Kept
                | CarryStatus::LeftOut
                | CarryStatus::CodeOnly
                | CarryStatus::Missing
                | CarryStatus::Refused
        ) {
            continue;
        }
        let features: Vec<&FeatureCarry> = check
            .features
            .iter()
            .filter(|f| f.status == status)
            .collect();
        with_reason(&mut out, label, &features);
    }
    if !check.unexpected.is_empty() {
        let _ = writeln!(out, "  declarations no feature explains:");
        for path in &check.unexpected {
            let _ = writeln!(out, "    {path}");
        }
    }
    out
}

/// What `java2horizon check-carry --events` prints.
pub fn events(check: &EventsCheck) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "hook hints against the porter's events table: {} names, {} agree, {} differ, {} only the porter knows, {} not scanned",
        check.names.len(),
        check.agree,
        check.differ,
        check.porter_only,
        check.not_scanned
    );
    for name in &check.names {
        let porter = match &name.porter {
            Some(answer) => {
                let under = name
                    .under
                    .as_ref()
                    .map(|u| format!(" (as {u})"))
                    .unwrap_or_default();
                format!("{}{under}", answer.describe())
            }
            None => "no row".to_owned(),
        };
        let _ = writeln!(
            out,
            "  {:<11} {}: j2h {}; porter {}",
            name.verdict.as_str(),
            name.name,
            if name.ir_hooks.is_empty() {
                "no hook".to_owned()
            } else {
                name.ir_hooks.join(", ")
            },
            porter
        );
    }
    out
}
