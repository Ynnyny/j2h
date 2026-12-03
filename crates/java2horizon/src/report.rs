//! The JSON report `java2horizon analyze` writes.
//!
//! The report is the short document: what the mod is, what was found in it,
//! and where the two long documents are. `analysis.json` holds every fact
//! the bytecode analyzer derived; `ir.json` holds the `JavaHorizonIR` the
//! later stages consume.

use std::collections::BTreeMap;

use j2h_core::analysis::{
    Analysis, EventSubscription, MixinInfo, Registration, Uncertainty,
};
use j2h_core::intake::LoadedMod;
use j2h_core::ir::{Generator, JavaHorizonIr, Totals};
use j2h_core::metadata::ModMetadata;
use serde::{Deserialize, Serialize};

/// Version of the report format. Bumped when a field changes meaning.
pub const REPORT_VERSION: u32 = 1;

/// One jar the run read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFile {
    /// The file name, without directories: a report does not record where
    /// the jar was on the machine that produced it.
    pub file: String,
    pub sha256: String,
    pub size: u64,
}

/// What the jar holds besides its classes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceSummary {
    pub total: usize,
    pub by_kind: BTreeMap<String, usize>,
    pub namespaces: Vec<String>,
    /// Entries whose path was unsafe. Recorded, never read.
    pub refused_paths: Vec<String>,
}

/// What the analyzer found, without the per-method detail.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Findings {
    pub classes: usize,
    pub events: Vec<EventSubscription>,
    pub mixins: Vec<MixinInfo>,
    pub registrations: Vec<Registration>,
    /// Count of uses per category: `networking`, `commands`, `capabilities`,
    /// `attachments`, `config`, `reflection`, `dynamic`.
    pub api_uses: BTreeMap<String, usize>,
    /// Classes the mod names that are neither its own nor in the dependency
    /// jars given to the analyzer.
    pub unresolved_classes: Vec<String>,
    pub uncertainties: Vec<Uncertainty>,
}

/// The files of the run that hold the full detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Documents {
    pub analysis: String,
    pub ir: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub report_version: u32,
    pub generator: Generator,
    pub source: SourceFile,
    pub dependencies: Vec<SourceFile>,
    pub metadata: ModMetadata,
    pub resources: ResourceSummary,
    pub findings: Findings,
    pub totals: Totals,
    pub documents: Documents,
}

/// The generator stamp every document of a run carries.
pub fn generator() -> Generator {
    Generator {
        name: "java2horizon".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

impl Report {
    pub fn build(
        loaded: &LoadedMod,
        source: SourceFile,
        dependencies: Vec<SourceFile>,
        analysis: &Analysis,
        ir: &JavaHorizonIr,
        documents: Documents,
    ) -> Self {
        let mut api_uses = BTreeMap::new();
        for (name, uses) in [
            ("networking", &analysis.networking),
            ("commands", &analysis.commands),
            ("capabilities", &analysis.capabilities),
            ("attachments", &analysis.attachments),
            ("config", &analysis.config),
            ("reflection", &analysis.reflection),
            ("dynamic", &analysis.dynamic),
        ] {
            if !uses.is_empty() {
                api_uses.insert(name.to_owned(), uses.len());
            }
        }
        Self {
            report_version: REPORT_VERSION,
            generator: generator(),
            source,
            dependencies,
            metadata: loaded.metadata.clone(),
            resources: ResourceSummary {
                total: loaded.resources.len(),
                by_kind: loaded
                    .resource_counts()
                    .into_iter()
                    .map(|(kind, count)| (kind.to_owned(), count))
                    .collect(),
                namespaces: loaded.namespaces().into_iter().collect(),
                refused_paths: loaded.refused_paths.clone(),
            },
            findings: Findings {
                classes: analysis.classes.len(),
                events: analysis.events.clone(),
                mixins: analysis.mixins.clone(),
                registrations: analysis.registrations.clone(),
                api_uses,
                unresolved_classes: analysis.unresolved_classes.iter().cloned().collect(),
                uncertainties: analysis.uncertainties.clone(),
            },
            totals: ir.totals.clone(),
            documents,
        }
    }
}
