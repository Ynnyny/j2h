//! Module D: `JavaHorizonIR`, the versioned description of a mod that the
//! translation, verification and packaging stages all read.
//!
//! The IR is produced by rule from what intake and the bytecode analyzer
//! found. Every feature carries where it came from, what it depends on, what
//! it reads and writes, what it needs from Horizon, and how sure the rule
//! that produced it is. A feature is never marked converted or verified by
//! this module: only the stages that do that work may set those fields.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::analysis::Confidence;
use crate::metadata::Side;

/// The version of the IR this crate reads and writes. A consumer that does
/// not know the version must refuse the file.
///
/// Version 2 made `RequiredCapability::hook_hints` a list of hints that each
/// say where the hook name came from.
pub const IR_VERSION: u32 = 2;

/// The six kinds of thing a mod can contain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Blocks, items, recipes, loot tables, tags, worldgen, assets.
    Content,
    /// Behaviour a player meets: block and item behaviour, commands, events
    /// that change the world or the player.
    Gameplay,
    /// Lifecycle and state: entry points, ticking, persistence, mixins.
    GameLogic,
    /// Rendering, screens and anything else that runs on the client.
    Client,
    /// Packets, payloads and channels between client and server.
    Communication,
    /// Configuration, capabilities, attachments and other mods' APIs.
    Integration,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Gameplay => "gameplay",
            Self::GameLogic => "game_logic",
            Self::Client => "client",
            Self::Communication => "communication",
            Self::Integration => "integration",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureKind {
    Block,
    Item,
    BlockEntity,
    Entity,
    Menu,
    Screen,
    Renderer,
    Recipe,
    LootTable,
    Tag,
    Worldgen,
    Advancement,
    Structure,
    /// An overridden method of a game class: `Block.use`, `Item.use`, ...
    Behaviour,
    EventHandler,
    Mixin,
    Command,
    Network,
    Config,
    Capability,
    Attachment,
    EntryPoint,
    Reflection,
    Other,
}

impl FeatureKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Item => "item",
            Self::BlockEntity => "block_entity",
            Self::Entity => "entity",
            Self::Menu => "menu",
            Self::Screen => "screen",
            Self::Renderer => "renderer",
            Self::Recipe => "recipe",
            Self::LootTable => "loot_table",
            Self::Tag => "tag",
            Self::Worldgen => "worldgen",
            Self::Advancement => "advancement",
            Self::Structure => "structure",
            Self::Behaviour => "behaviour",
            Self::EventHandler => "event_handler",
            Self::Mixin => "mixin",
            Self::Command => "command",
            Self::Network => "network",
            Self::Config => "config",
            Self::Capability => "capability",
            Self::Attachment => "attachment",
            Self::EntryPoint => "entry_point",
            Self::Reflection => "reflection",
            Self::Other => "other",
        }
    }
}

/// How far a feature has got. Only the conversion and verification stages
/// move a feature past `Pending`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversionStatus {
    /// Nothing has been generated for it yet.
    #[default]
    Pending,
    /// Generated, and the generator believes it is behaviourally the same.
    Exact,
    /// Generated and shown equal to the original by tests.
    Verified,
    /// Generated in part; the rest is listed in the gap record.
    Partial,
    /// Cannot be generated with the Horizon API as it stands.
    Unsupported,
    /// Generated but not yet tested.
    Untested,
    /// Not enough is known to say.
    Unknown,
}

impl ConversionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Exact => "exact",
            Self::Verified => "verified",
            Self::Partial => "partial",
            Self::Unsupported => "unsupported",
            Self::Untested => "untested",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestStatus {
    #[default]
    NotRun,
    Pass,
    Fail,
    /// No test can be written for it as things stand.
    NotApplicable,
}

impl TestStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotRun => "not_run",
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::NotApplicable => "not_applicable",
        }
    }
}

/// The route a feature is expected to take. This is a proposal made from the
/// shape of the feature, not a decision: the plan stage confirms it against
/// the pinned Horizon SDK.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    /// A data or asset file under the mod's namespace.
    Content,
    /// Rust against the Horizon hook API.
    Hooks,
    /// A native mod pinned to one Horizon build. Unsandboxed: needs the
    /// user's explicit approval to build or run.
    Native,
    /// Nothing equivalent exists; recorded as an API gap.
    Gap,
}

impl Route {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Hooks => "hooks",
            Self::Native => "native",
            Self::Gap => "gap",
        }
    }
}

/// Where a hook hint comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HookHintOrigin {
    /// The official Horizon hook catalog declares this hook for the Java
    /// event, callback or vanilla method the mod used.
    OfficialCatalog,
    /// Written by hand in `loader_events.rs`: the catalog declares no
    /// counterpart for the loader callback the mod used.
    HandWritten,
}

impl HookHintOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OfficialCatalog => "official-catalog",
            Self::HandWritten => "hand-written",
        }
    }
}

/// A Horizon hook to look at for a capability, and where the name came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookHint {
    /// The method name in `impl Hooks`.
    pub hook: String,
    pub origin: HookHintOrigin,
    /// What the mapping rests on: the NeoForge event the catalog declares
    /// for the hook, `vanilla:<method>`, or empty when the catalog declares
    /// no Java counterpart and the hook is known by its name alone.
    #[serde(skip_serializing_if = "String::is_empty", default)]
    pub via: String,
}

impl HookHint {
    pub fn official(hook: impl Into<String>, via: impl Into<String>) -> Self {
        Self {
            hook: hook.into(),
            origin: HookHintOrigin::OfficialCatalog,
            via: via.into(),
        }
    }

    pub fn hand_written(hook: impl Into<String>, via: impl Into<String>) -> Self {
        Self {
            hook: hook.into(),
            origin: HookHintOrigin::HandWritten,
            via: via.into(),
        }
    }
}

/// Something a feature needs Horizon to be able to do.
///
/// This names a capability, not an API symbol. The symbol is found in the
/// pinned build's SDK, and until the conversion stage has looked the feature
/// stays `Pending`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequiredCapability {
    /// A stable name for the capability (`block.use`, `event.block_break`).
    pub capability: String,
    /// What the mod needs it to do, in the mod's terms.
    pub need: String,
    /// The Java API the mod used for it.
    pub java_api: String,
    /// The Horizon hooks to look at, each with where its name came from.
    /// Empty when nothing is known: a hint is never a guess.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub hook_hints: Vec<HookHint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLocation {
    /// The archive path, or `bytecode` when the feature comes from a class.
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Io {
    pub name: String,
    /// The Java type, as an internal name or descriptor type.
    pub java_type: String,
}

/// One unit of the mod: something that can be converted and tested on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feature {
    /// Unique within the mod: `<kind>:<name>`.
    pub id: String,
    pub kind: FeatureKind,
    pub category: Category,
    /// The registry id, the handler name or the file name.
    pub name: String,
    pub description: String,
    pub source: Vec<SourceLocation>,
    /// Ids of features this one needs.
    pub depends_on: Vec<String>,
    pub inputs: Vec<Io>,
    pub outputs: Vec<Io>,
    /// Fields and game state the feature writes.
    pub state_mutations: Vec<String>,
    /// Events the feature listens to or fires.
    pub events: Vec<String>,
    /// Calls out to the game or to other mods that change something.
    pub side_effects: Vec<String>,
    pub side: Side,
    pub proposed_route: Route,
    pub required_capabilities: Vec<RequiredCapability>,
    pub conversion: ConversionStatus,
    pub tests: TestStatus,
    pub confidence: Confidence,
    /// Why the rules decided what they did, in words.
    pub evidence: Vec<String>,
}

impl Feature {
    pub fn new(kind: FeatureKind, category: Category, name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            id: format!("{}:{name}", kind.as_str()),
            kind,
            category,
            name,
            description: String::new(),
            source: Vec::new(),
            depends_on: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            state_mutations: Vec::new(),
            events: Vec::new(),
            side_effects: Vec::new(),
            side: Side::Unknown,
            proposed_route: Route::Content,
            required_capabilities: Vec::new(),
            conversion: ConversionStatus::Pending,
            tests: TestStatus::NotRun,
            confidence: Confidence::High,
            evidence: Vec::new(),
        }
    }

    pub fn depends_on(&mut self, id: impl Into<String>) {
        let id = id.into();
        if !self.depends_on.contains(&id) {
            self.depends_on.push(id);
        }
    }

    pub fn note(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !self.evidence.contains(&text) {
            self.evidence.push(text);
        }
    }

    pub fn touch(&mut self, location: SourceLocation) {
        if !self.source.contains(&location) {
            self.source.push(location);
        }
    }
}

/// A dependency on another mod or on the platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IrDependency {
    pub id: String,
    /// `required`, `optional`, `suggested`, `incompatible`, `breaks`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_range: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    /// `platform` for Minecraft, Java and the loader itself; `mod` otherwise.
    pub role: String,
    /// The file the declaration came from.
    pub declared_in: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IrUncertainty {
    pub kind: String,
    pub subject: String,
    pub message: String,
    /// The feature the uncertainty affects, when it belongs to one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceMod {
    pub file: String,
    pub sha256: String,
    pub loader: String,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub authors: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minecraft: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java: Option<String>,
    /// The highest class file major version in the jar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_bytecode: Option<u16>,
    /// The same, as a Java feature release (`21` for major 65).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_release: Option<u16>,
    pub side: Side,
    pub classes: usize,
    pub resources: BTreeMap<String, usize>,
    /// Entries whose path was unsafe. Recorded, never read.
    pub refused_paths: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    pub features: usize,
    pub by_category: BTreeMap<String, usize>,
    pub by_kind: BTreeMap<String, usize>,
    pub by_status: BTreeMap<String, usize>,
    pub by_route: BTreeMap<String, usize>,
    pub uncertainties: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Generator {
    pub name: String,
    pub version: String,
}

/// The whole mod, as the later stages see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JavaHorizonIr {
    pub ir_version: u32,
    pub generator: Generator,
    pub source: SourceMod,
    pub features: Vec<Feature>,
    pub dependencies: Vec<IrDependency>,
    pub uncertainties: Vec<IrUncertainty>,
    pub totals: Totals,
}

impl JavaHorizonIr {
    pub fn feature(&self, id: &str) -> Option<&Feature> {
        self.features.iter().find(|f| f.id == id)
    }

    /// Recomputes `totals` from the features. Called after features change.
    pub fn recount(&mut self) {
        let mut totals = Totals {
            features: self.features.len(),
            uncertainties: self.uncertainties.len(),
            ..Totals::default()
        };
        for f in &self.features {
            *totals.by_category.entry(f.category.as_str().to_owned()).or_insert(0) += 1;
            *totals.by_kind.entry(f.kind.as_str().to_owned()).or_insert(0) += 1;
            *totals
                .by_status
                .entry(f.conversion.as_str().to_owned())
                .or_insert(0) += 1;
            *totals
                .by_route
                .entry(f.proposed_route.as_str().to_owned())
                .or_insert(0) += 1;
        }
        self.totals = totals;
    }

    /// Reads an IR file, refusing a version this build does not know.
    pub fn from_json(text: &str) -> Result<Self, IrError> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| IrError::Json(e.to_string()))?;
        match value.get("ir_version").and_then(serde_json::Value::as_u64) {
            Some(v) if v == u64::from(IR_VERSION) => {}
            Some(v) => return Err(IrError::Version(v)),
            None => return Err(IrError::MissingVersion),
        }
        serde_json::from_value(value).map_err(|e| IrError::Json(e.to_string()))
    }
}

#[derive(Debug)]
pub enum IrError {
    Json(String),
    MissingVersion,
    Version(u64),
}

impl std::fmt::Display for IrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(e) => write!(f, "IR is not valid JSON for this version: {e}"),
            Self::MissingVersion => write!(f, "IR has no ir_version field"),
            Self::Version(v) => write!(
                f,
                "IR version {v} is not the version this build reads ({IR_VERSION})"
            ),
        }
    }
}

impl std::error::Error for IrError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> JavaHorizonIr {
        let mut block = Feature::new(FeatureKind::Block, Category::Content, "ns:ruby_block");
        block.note("blockstate file");
        let mut behaviour = Feature::new(FeatureKind::Behaviour, Category::Gameplay, "ns:ruby_block/use");
        behaviour.depends_on(block.id.clone());
        behaviour.proposed_route = Route::Hooks;
        let mut ir = JavaHorizonIr {
            ir_version: IR_VERSION,
            generator: Generator {
                name: "java2horizon".to_owned(),
                version: "0.1.0".to_owned(),
            },
            source: SourceMod {
                file: "mod.jar".to_owned(),
                sha256: "0".repeat(64),
                loader: "fabric".to_owned(),
                id: "ns".to_owned(),
                name: None,
                version: None,
                license: None,
                authors: Vec::new(),
                minecraft: None,
                java: None,
                java_bytecode: Some(65),
                java_release: Some(21),
                side: Side::Both,
                classes: 0,
                resources: BTreeMap::new(),
                refused_paths: Vec::new(),
            },
            features: vec![block, behaviour],
            dependencies: Vec::new(),
            uncertainties: Vec::new(),
            totals: Totals::default(),
        };
        ir.recount();
        ir
    }

    #[test]
    fn ids_are_kind_prefixed_and_unique() {
        let ir = sample();
        assert_eq!(ir.features[0].id, "block:ns:ruby_block");
        assert_eq!(ir.features[1].id, "behaviour:ns:ruby_block/use");
        let mut ids: Vec<&str> = ir.features.iter().map(|f| f.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ir.features.len());
    }

    #[test]
    fn totals_follow_the_features() {
        let ir = sample();
        assert_eq!(ir.totals.features, 2);
        assert_eq!(ir.totals.by_category["content"], 1);
        assert_eq!(ir.totals.by_category["gameplay"], 1);
        assert_eq!(ir.totals.by_route["content"], 1);
        assert_eq!(ir.totals.by_route["hooks"], 1);
        // Nothing is converted or tested by the IR builder.
        assert_eq!(ir.totals.by_status["pending"], 2);
    }

    #[test]
    fn round_trips_through_json() {
        let ir = sample();
        let text = serde_json::to_string(&ir).expect("serialize");
        let back = JavaHorizonIr::from_json(&text).expect("parse");
        assert_eq!(ir, back);
    }

    #[test]
    fn refuses_an_unknown_ir_version() {
        let ir = sample();
        let mut value = serde_json::to_value(&ir).expect("value");
        value["ir_version"] = serde_json::json!(99);
        let text = value.to_string();
        assert!(matches!(JavaHorizonIr::from_json(&text), Err(IrError::Version(99))));
        let mut value = serde_json::to_value(&ir).expect("value");
        value.as_object_mut().unwrap().remove("ir_version");
        assert!(matches!(
            JavaHorizonIr::from_json(&value.to_string()),
            Err(IrError::MissingVersion)
        ));
    }

    #[test]
    fn a_new_feature_starts_pending_and_untested() {
        let f = Feature::new(FeatureKind::Item, Category::Content, "ns:ruby");
        assert_eq!(f.conversion, ConversionStatus::Pending);
        assert_eq!(f.tests, TestStatus::NotRun);
    }
}
