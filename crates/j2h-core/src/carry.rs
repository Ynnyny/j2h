//! Checking the porter's result against the IR.
//!
//! The porter (`horizon-port-pack check <jar> <out>`) carries a mod's assets
//! and data over and writes what it left out. This module reads that output
//! and says, for every content feature of the IR, whether the porter carried
//! it, declared it, left it out with a reason, or missed it.
//!
//! Ids come from the `carry/` tree and from `carry-report.json`. `check.json`
//! is read for the porter's verdict and summary only: its `skipped` lines are
//! counts and reasons, not ids.
//!
//! The porter's `events` table is read for the second check: the IR's hook
//! hints against the hooks the porter answers with for the same NeoForge name.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::ir::{Category, Feature, FeatureKind, JavaHorizonIr};

/// The most files read from one porter output directory.
pub const MAX_FILES: usize = 200_000;
/// The deepest directory tree read from a porter output directory.
const MAX_DEPTH: usize = 64;

/// The data folders 1.21 renamed to the singular. The porter carries a mod
/// made for an older version under the new names.
const RENAMED_IN_1_21: [(&str, &str); 13] = [
    ("recipes", "recipe"),
    ("loot_tables", "loot_table"),
    ("structures", "structure"),
    ("advancements", "advancement"),
    ("predicates", "predicate"),
    ("item_modifiers", "item_modifier"),
    ("functions", "function"),
    ("tags/blocks", "tags/block"),
    ("tags/items", "tags/item"),
    ("tags/entity_types", "tags/entity_type"),
    ("tags/fluids", "tags/fluid"),
    ("tags/game_events", "tags/game_event"),
    ("tags/functions", "tags/function"),
];

/// The 1.21 name of a data file in a folder 1.21 renamed
/// (`data/m/recipes/a.json` is `data/m/recipe/a.json`); `None` for any other
/// path.
pub fn renamed_in_1_21(name: &str) -> Option<String> {
    let (ns, rest) = name.strip_prefix("data/")?.split_once('/')?;
    RENAMED_IN_1_21.iter().find_map(|(before, after)| {
        let file = rest.strip_prefix(before)?.strip_prefix('/')?;
        (!file.is_empty() && !file.ends_with('/')).then(|| format!("data/{ns}/{after}/{file}"))
    })
}

#[derive(Debug)]
pub enum CarryError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Json {
        path: PathBuf,
        message: String,
    },
    NotADirectory {
        path: PathBuf,
    },
    TooManyFiles {
        path: PathBuf,
    },
}

impl fmt::Display for CarryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Json { path, message } => write!(f, "{}: {message}", path.display()),
            Self::NotADirectory { path } => {
                write!(f, "{} is not a directory", path.display())
            }
            Self::TooManyFiles { path } => {
                write!(f, "{} holds more than {MAX_FILES} files", path.display())
            }
        }
    }
}

impl std::error::Error for CarryError {}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> CarryError + '_ {
    move |source| CarryError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// The fields of the porter's `carry-report.json` this check reads. The
/// porter may add fields; unknown ones are ignored, and a field it stops
/// writing reads as empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct CarryReport {
    /// Made for 1.20 or older: its data files were carried under 1.21's
    /// folder names.
    pub old_layout: bool,
    pub copied: usize,
    pub namespaces: Vec<String>,
    /// Files outside what a content mod may hold, kept in `outside/`.
    pub outside: Vec<String>,
    /// Files of the mod's own content the game would refuse, kept in
    /// `outside/` too, with why.
    pub unreadable: BTreeMap<String, String>,
    pub recipes_upgraded: usize,
    /// Recipes left as they were, by file name under the recipe folder.
    pub recipes_kept: Vec<String>,
    /// Recipes whose result is an item the porter did not declare, moved to
    /// `outside/`.
    pub recipes_unregistered: Vec<String>,
    /// Recipes whose NeoForge conditions do not pass, moved to `outside/`.
    pub recipes_off: Vec<String>,
    /// Declared blocks and their vanilla templates.
    pub blocks: BTreeMap<String, String>,
    /// What a declared block's template does not reproduce.
    pub differences: BTreeMap<String, Vec<String>>,
    /// Blocks left out, and why.
    pub blocks_unknown: BTreeMap<String, String>,
    pub items: usize,
    /// Items left out, and why.
    pub items_unknown: BTreeMap<String, String>,
}

/// The fields of the porter's `check.json` this check reads. `verdict` is
/// the porter's own word: `works`, `partly` or `no`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckSummary {
    pub mod_id: String,
    pub verdict: String,
    pub summary: String,
    pub ports: Vec<String>,
    pub skipped: Vec<String>,
}

/// What one `horizon-port-pack check <jar> <out>` wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PorterOutput {
    /// The files under `carry/`, by path relative to it.
    pub carry: BTreeSet<String>,
    /// The files under `outside/`, by path relative to it.
    pub outside: BTreeSet<String>,
    /// `carry-report.json`. Absent when the porter carried nothing.
    pub report: Option<CarryReport>,
    /// `check.json`.
    pub check: Option<CheckSummary>,
}

impl PorterOutput {
    /// Reads a porter output directory. A `carry/` or `outside/` tree is
    /// listed, not followed through symbolic links, and nothing else in the
    /// directory is read.
    pub fn read(dir: &Path) -> Result<Self, CarryError> {
        if !fs::metadata(dir).map_err(io_error(dir))?.is_dir() {
            return Err(CarryError::NotADirectory {
                path: dir.to_path_buf(),
            });
        }
        let mut carry = BTreeSet::new();
        let mut outside = BTreeSet::new();
        let mut count = 0;
        for (name, files) in [("carry", &mut carry), ("outside", &mut outside)] {
            let root = dir.join(name);
            if root.is_dir() {
                walk(&root, &root, files, &mut count)?;
            }
        }
        Ok(Self {
            carry,
            outside,
            report: read_json(&dir.join("carry-report.json"))?,
            check: read_json(&dir.join("check.json"))?,
        })
    }

    /// Whether the porter declined the mod: nothing carried and no report.
    fn refused(&self) -> bool {
        self.report.is_none() && self.carry.is_empty()
    }
}

fn walk(
    root: &Path,
    dir: &Path,
    out: &mut BTreeSet<String>,
    count: &mut usize,
) -> Result<(), CarryError> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(io_error(dir))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    for path in entries {
        let file_type = fs::symlink_metadata(&path)
            .map_err(io_error(&path))?
            .file_type();
        if file_type.is_dir() {
            let depth = path
                .strip_prefix(root)
                .map(|rel| rel.components().count())
                .unwrap_or(0);
            if depth < MAX_DEPTH {
                walk(root, &path, out, count)?;
            }
        } else if file_type.is_file() {
            *count += 1;
            if *count > MAX_FILES {
                return Err(CarryError::TooManyFiles {
                    path: root.to_path_buf(),
                });
            }
            if let Ok(rel) = path.strip_prefix(root) {
                out.insert(rel.to_string_lossy().replace('\\', "/"));
            }
        }
        // Symbolic links and other entries are not read.
    }
    Ok(())
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, CarryError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(path)(e)),
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| CarryError::Json {
            path: path.to_path_buf(),
            message: e.to_string(),
        })
}

/// What the porter did with one content feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CarryStatus {
    /// Every file it is made of is in `carry/`.
    Carried,
    /// The porter wrote a Horizon declaration for it.
    Declared,
    /// An item that needs no declaration of its own: its block's declaration
    /// gives it its block item.
    Implied,
    /// In `carry/`, left as it was: the porter has no Horizon form for it.
    Kept,
    /// The porter names it and says why it was left out.
    LeftOut,
    /// Nothing to carry: it exists only in the mod's code.
    CodeOnly,
    /// Expected in `carry/` and not there, with nothing said about it.
    Missing,
    /// The porter declined the mod, so nothing was carried.
    Refused,
}

impl CarryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Carried => "carried",
            Self::Declared => "declared",
            Self::Implied => "implied",
            Self::Kept => "kept",
            Self::LeftOut => "left_out",
            Self::CodeOnly => "code_only",
            Self::Missing => "missing",
            Self::Refused => "refused",
        }
    }

    /// Whether the porter's result accounts for the feature.
    pub fn is_accounted(self) -> bool {
        !matches!(self, Self::Missing | Self::Refused)
    }
}

/// Where the porter put one file of a feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FilePlace {
    Carry,
    /// In `outside/`, for review.
    Outside,
    Absent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileCarry {
    /// The path in the mod jar.
    pub path: String,
    pub place: FilePlace,
    /// The path in `carry/`, when it is there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carried_as: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeatureCarry {
    /// The feature's id in the IR.
    pub id: String,
    pub kind: FeatureKind,
    pub name: String,
    pub status: CarryStatus,
    /// The files the feature is made of, and where each one went.
    pub files: Vec<FileCarry>,
    /// The Horizon declaration that belongs to it, for a block or an item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declaration: Option<String>,
    /// The vanilla block or item the declaration is built on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// What the template does not reproduce.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub differences: Vec<String>,
    /// Why it was left out, kept as it was, or not carried.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CarryTotals {
    pub features: usize,
    pub by_status: BTreeMap<String, usize>,
    pub missing: usize,
    pub refused: usize,
    pub files_in_carry: usize,
    pub declarations: usize,
    pub unexpected: usize,
}

/// The result of reading one porter output against one IR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CarryCheck {
    pub mod_id: String,
    /// The porter's own verdict and summary.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub porter: Option<CheckSummary>,
    pub features: Vec<FeatureCarry>,
    /// Declarations in `carry/` that no feature of the IR explains.
    pub unexpected: Vec<String>,
    pub totals: CarryTotals,
    /// Every content feature is accounted for, and the porter carried the mod.
    pub complete: bool,
}

/// The Horizon declaration that belongs to a block or an item.
fn declaration_path(feature: &Feature) -> Option<String> {
    declaration_for(feature.kind, &feature.name)
}

fn declaration_for(kind: FeatureKind, name: &str) -> Option<String> {
    let folder = match kind {
        FeatureKind::Block => "block",
        FeatureKind::Item => "item",
        _ => return None,
    };
    let (ns, name) = name.split_once(':')?;
    if ns.is_empty() || name.is_empty() || name.contains('/') {
        return None;
    }
    Some(format!("data/{ns}/horizon/{folder}/{name}.json"))
}

/// Whether a path in `carry/` is a Horizon declaration.
fn is_declaration(path: &str) -> bool {
    let mut parts = path.split('/');
    parts.next() == Some("data")
        && parts.next().is_some()
        && parts.next() == Some("horizon")
        && parts.next().is_some()
}

/// The name a feature has inside its namespace, which is how the porter's
/// report names blocks and items.
fn bare_name(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, bare)| bare)
}

/// The path of a recipe relative to its namespace's recipe folder, which is
/// how the porter's report names recipes.
fn recipe_file(path: &str) -> Option<&str> {
    path.strip_prefix("data/")?
        .split_once('/')?
        .1
        .strip_prefix("recipe/")
}

fn locate(porter: &PorterOutput, path: &str) -> FileCarry {
    let renamed = renamed_in_1_21(path);
    let carried = |carried_as: String| FileCarry {
        path: path.to_owned(),
        place: FilePlace::Carry,
        carried_as: Some(carried_as),
    };
    if porter.carry.contains(path) {
        return carried(path.to_owned());
    }
    if let Some(new) = &renamed {
        if porter.carry.contains(new) {
            return carried(new.clone());
        }
    }
    let in_outside = |candidate: &str| {
        porter.outside.contains(candidate)
            || porter.report.as_ref().is_some_and(|r| {
                r.outside.iter().any(|p| p == candidate) || r.unreadable.contains_key(candidate)
            })
    };
    let place = if in_outside(path) || renamed.as_deref().is_some_and(in_outside) {
        FilePlace::Outside
    } else {
        FilePlace::Absent
    };
    FileCarry {
        path: path.to_owned(),
        place,
        carried_as: None,
    }
}

/// Why the porter keeps a file in `outside/`.
fn outside_reason(porter: &PorterOutput, path: &str) -> String {
    let unreadable = porter.report.as_ref().map(|r| &r.unreadable);
    unreadable
        .and_then(|table| table.get(path))
        .or_else(|| renamed_in_1_21(path).and_then(|new| unreadable?.get(&new)))
        .cloned()
        .unwrap_or_else(|| "kept in outside/ for review".to_owned())
}

fn check_feature(feature: &Feature, porter: &PorterOutput) -> FeatureCarry {
    let files: Vec<FileCarry> = feature
        .source
        .iter()
        .filter(|s| !s.file.is_empty() && s.file != "bytecode")
        .map(|s| locate(porter, &s.file))
        .collect();
    let declaration = declaration_path(feature);
    let declared = declaration
        .as_ref()
        .is_some_and(|path| porter.carry.contains(path));
    let report = porter.report.as_ref();
    let bare = bare_name(&feature.name);
    let all_carried =
        !files.is_empty() && files.iter().all(|f| f.place == FilePlace::Carry);
    let any_absent = files.iter().any(|f| f.place == FilePlace::Absent);

    let code_only = || {
        (
            CarryStatus::CodeOnly,
            Some("it exists only in the mod's code; there is no file to carry".to_owned()),
        )
    };
    let mut template = None;
    let mut differences = Vec::new();
    let (status, reason) = if porter.refused() {
        let why = porter
            .check
            .as_ref()
            .map(|c| c.summary.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "the porter carried nothing".to_owned());
        (CarryStatus::Refused, Some(why))
    } else {
        match feature.kind {
            FeatureKind::Block | FeatureKind::Item => {
                // A block gets a block item of its own id, so an item whose
                // block is declared needs no declaration of its own.
                let block_declared = feature.kind == FeatureKind::Item
                    && declaration_for(FeatureKind::Block, &feature.name)
                        .is_some_and(|path| porter.carry.contains(&path));
                let unknown = report.and_then(|r| {
                    let table = if feature.kind == FeatureKind::Block {
                        &r.blocks_unknown
                    } else {
                        &r.items_unknown
                    };
                    table
                        .get(&feature.name)
                        .or_else(|| table.get(bare))
                        .cloned()
                });
                // An item of a block that was left out is left out with it.
                let block_unknown = (feature.kind == FeatureKind::Item)
                    .then(|| {
                        report.and_then(|r| {
                            r.blocks_unknown
                                .get(&feature.name)
                                .or_else(|| r.blocks_unknown.get(bare))
                        })
                    })
                    .flatten();
                if declared {
                    if feature.kind == FeatureKind::Block {
                        template = report
                            .and_then(|r| r.blocks.get(&feature.name).or_else(|| r.blocks.get(bare)))
                            .cloned();
                        differences = report
                            .and_then(|r| {
                                r.differences.get(&feature.name).or_else(|| r.differences.get(bare))
                            })
                            .cloned()
                            .unwrap_or_default();
                    }
                    (CarryStatus::Declared, None)
                } else if block_declared {
                    (CarryStatus::Implied, None)
                } else if let Some(why) = unknown {
                    (CarryStatus::LeftOut, Some(why))
                } else if let Some(why) = block_unknown {
                    (
                        CarryStatus::LeftOut,
                        Some(format!("its block was left out: {why}")),
                    )
                } else if files.is_empty() {
                    code_only()
                } else {
                    (CarryStatus::Missing, None)
                }
            }
            FeatureKind::Recipe => {
                // The porter names recipes by their file under the recipe
                // folder, whether or not the file was carried.
                let file: Option<String> = files
                    .iter()
                    .find_map(|f| {
                        f.carried_as
                            .clone()
                            .or_else(|| renamed_in_1_21(&f.path))
                            .or_else(|| Some(f.path.clone()))
                    })
                    .and_then(|path| recipe_file(&path).map(str::to_owned));
                let kept = report.is_some_and(|r| {
                    file.as_deref()
                        .is_some_and(|file| r.recipes_kept.iter().any(|k| k == file))
                });
                if files.is_empty() {
                    code_only()
                } else if all_carried && kept {
                    (
                        CarryStatus::Kept,
                        Some("the porter has no Horizon form for it; the file was left as it was".to_owned()),
                    )
                } else if all_carried {
                    (CarryStatus::Carried, None)
                } else if let Some(why) = report.and_then(|r| {
                    let named = |list: &[String]| {
                        matches!(&file, Some(file) if list.iter().any(|k| k == file))
                    };
                    if named(&r.recipes_unregistered) {
                        Some("its result is an item the porter did not declare; moved to outside/".to_owned())
                    } else if named(&r.recipes_off) {
                        Some("its NeoForge conditions do not pass; moved to outside/".to_owned())
                    } else {
                        None
                    }
                }) {
                    (CarryStatus::LeftOut, Some(why))
                } else if !any_absent {
                    let why = files
                        .iter()
                        .find(|f| f.place == FilePlace::Outside)
                        .map(|f| outside_reason(porter, &f.path))
                        .unwrap_or_default();
                    (CarryStatus::LeftOut, Some(why))
                } else {
                    (CarryStatus::Missing, None)
                }
            }
            _ => {
                if files.is_empty() {
                    code_only()
                } else if all_carried {
                    (CarryStatus::Carried, None)
                } else if any_absent {
                    (CarryStatus::Missing, None)
                } else {
                    let why = files
                        .iter()
                        .find(|f| f.place == FilePlace::Outside)
                        .map(|f| outside_reason(porter, &f.path))
                        .unwrap_or_default();
                    (CarryStatus::LeftOut, Some(why))
                }
            }
        }
    };

    FeatureCarry {
        id: feature.id.clone(),
        kind: feature.kind,
        name: feature.name.clone(),
        status,
        files,
        declaration: declaration.filter(|_| declared),
        template,
        differences,
        reason,
    }
}

/// Reads one porter output against one IR: every content feature of the IR,
/// and what became of it.
pub fn check(ir: &JavaHorizonIr, porter: &PorterOutput) -> CarryCheck {
    let features: Vec<FeatureCarry> = ir
        .features
        .iter()
        .filter(|f| f.category == Category::Content)
        .map(|f| check_feature(f, porter))
        .collect();

    let explained: BTreeSet<&str> = features
        .iter()
        .filter_map(|f| f.declaration.as_deref())
        .collect();
    let unexpected: Vec<String> = porter
        .carry
        .iter()
        .filter(|path| is_declaration(path) && !explained.contains(path.as_str()))
        .cloned()
        .collect();

    let mut by_status: BTreeMap<String, usize> = BTreeMap::new();
    for status in [
        CarryStatus::Carried,
        CarryStatus::Declared,
        CarryStatus::Implied,
        CarryStatus::Kept,
        CarryStatus::LeftOut,
        CarryStatus::CodeOnly,
        CarryStatus::Missing,
        CarryStatus::Refused,
    ] {
        by_status.insert(status.as_str().to_owned(), 0);
    }
    for feature in &features {
        *by_status
            .entry(feature.status.as_str().to_owned())
            .or_insert(0) += 1;
    }
    let count = |status: CarryStatus| by_status.get(status.as_str()).copied().unwrap_or(0);
    let missing = count(CarryStatus::Missing);
    let refused = count(CarryStatus::Refused);
    let totals = CarryTotals {
        features: features.len(),
        by_status,
        missing,
        refused,
        files_in_carry: porter.carry.len(),
        declarations: explained.len(),
        unexpected: unexpected.len(),
    };
    CarryCheck {
        mod_id: ir.source.id.clone(),
        porter: porter.check.clone(),
        complete: missing == 0 && refused == 0,
        features,
        unexpected,
        totals,
    }
}

// ------------------------------------------------------------------ events

/// What the porter's `events` table answers for one NeoForge name. In JSON:
/// `{"kind": "hooked", "value": ["break_block"]}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Answer {
    /// The hooks whose counterpart the name is.
    Hooked(Vec<String>),
    /// The hooks of another phase, or of the events nested in it.
    Phase(Vec<String>),
    /// The hooks whose label says why they are not its counterpart.
    Noted(Vec<String>),
    /// No hook is needed: the registries or components that took its place.
    Data(Vec<String>),
    /// No hook, but another part of the mod API.
    Api(String),
    /// No hook by design: where the load phases do the event's work.
    Loading(String),
    /// No hook, and none to add.
    Unhooked(String),
    /// No hook and nothing else.
    None,
}

impl Answer {
    /// The hooks the answer names, when it names any.
    pub fn hooks(&self) -> &[String] {
        match self {
            Self::Hooked(h) | Self::Phase(h) | Self::Noted(h) | Self::Data(h) => h,
            _ => &[],
        }
    }

    /// The answer as the porter writes it, without the names in backticks.
    pub fn describe(&self) -> String {
        match self {
            Self::Hooked(h) => h.join(", "),
            Self::Phase(h) => format!("other phase: {}", h.join(", ")),
            Self::Noted(h) => format!("not quite: {}", h.join(", ")),
            Self::Data(h) => format!("data: {}", h.join(", ")),
            Self::Api(what) => format!("mod API: {what}"),
            Self::Loading(place) => format!("load phases: {place}"),
            Self::Unhooked(why) => format!("no hook: {why}"),
            Self::None => "none".to_owned(),
        }
    }
}

/// One row of the porter's `events` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EventRow {
    /// The NeoForge name, as the porter writes it (`ServerTickEvent.Post`).
    pub name: String,
    /// How many mods use it.
    pub mods: usize,
    pub answer: Answer,
    /// The name it was found under, when it is a name that changed.
    pub under: Option<String>,
    pub used_by: Vec<String>,
}

/// The words in backticks, in order.
fn codes(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else { break };
        out.push(after[..end].to_owned());
        rest = &after[end + 1..];
    }
    out
}

fn parse_answer(cell: &str) -> (Answer, Option<String>) {
    let mut text = cell.trim();
    let mut under = None;
    if let Some(rest) = text.strip_suffix(')') {
        if let Some(open) = rest.rfind("(as `") {
            let name = &rest[open + 5..];
            if let Some(name) = name.strip_suffix('`') {
                under = Some(name.to_owned());
                text = rest[..open].trim_end();
            }
        }
    }
    if let Some(body) = text.strip_prefix("other phase: ") {
        (Answer::Phase(codes(body)), under)
    } else if let Some(body) = text.strip_prefix("not quite: ") {
        (Answer::Noted(codes(body)), under)
    } else if let Some(body) = text.strip_prefix("data: ") {
        (Answer::Data(codes(body)), under)
    } else if let Some(body) = text.strip_prefix("mod API: ") {
        let what = codes(body).into_iter().next().unwrap_or_else(|| body.to_owned());
        (Answer::Api(what), under)
    } else if let Some(body) = text.strip_prefix("load phases: ") {
        (Answer::Loading(body.to_owned()), under)
    } else if let Some(body) = text.strip_prefix("no hook: ") {
        (Answer::Unhooked(body.to_owned()), under)
    } else if text == "none" {
        (Answer::None, under)
    } else {
        (Answer::Hooked(codes(text)), under)
    }
}

/// Reads the table `horizon-port-pack events` prints. Lines that are not
/// rows of the table are skipped, so the two summary lines above it and the
/// notes below it do not matter.
pub fn parse_events(text: &str) -> Vec<EventRow> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with('|') || !line.ends_with('|') {
            continue;
        }
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        if cells.len() != 4 {
            continue;
        }
        let Ok(mods) = cells[0].parse::<usize>() else {
            continue;
        };
        let Some(name) = cells[1].strip_prefix('`').and_then(|n| n.strip_suffix('`')) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let (answer, under) = parse_answer(cells[2]);
        rows.push(EventRow {
            name: name.to_owned(),
            mods,
            answer,
            under,
            used_by: cells[3]
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "…")
                .map(str::to_owned)
                .collect(),
        });
    }
    rows
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventVerdict {
    /// The IR's hints and the porter's hooks say the same thing.
    Agree,
    /// One side names a hook the other does not.
    Differ,
    /// The porter scanned a name the IR has no feature for.
    PorterOnly,
    /// The IR has a NeoForge handler the porter's table has no row for.
    NotScanned,
}

impl EventVerdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Agree => "agree",
            Self::Differ => "differ",
            Self::PorterOnly => "porter_only",
            Self::NotScanned => "not_scanned",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EventComparison {
    /// The NeoForge name, as the porter writes it.
    pub name: String,
    /// The hooks the IR hints for it.
    pub ir_hooks: Vec<String>,
    /// The porter's answer, when it has a row for the name.
    pub porter: Option<Answer>,
    /// The name the porter found it under, when it is a name that changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
    pub verdict: EventVerdict,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct EventsCheck {
    pub names: Vec<EventComparison>,
    pub agree: usize,
    pub differ: usize,
    pub porter_only: usize,
    pub not_scanned: usize,
}

fn simple_name(internal: &str) -> String {
    internal
        .rsplit('/')
        .next()
        .unwrap_or(internal)
        .replace('$', ".")
}

/// The NeoForge names the IR knows, each with the hooks it hints for it.
fn ir_names(ir: &JavaHorizonIr) -> BTreeMap<String, BTreeSet<String>> {
    let mut known: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for feature in &ir.features {
        let hints: BTreeSet<String> = feature
            .required_capabilities
            .iter()
            .flat_map(|c| c.hook_hints.iter().map(|h| h.hook.clone()))
            .collect();
        let names: Vec<String> = match feature.kind {
            FeatureKind::EventHandler => feature
                .events
                .iter()
                .filter(|e| e.starts_with("net/neoforged/"))
                .map(|e| simple_name(e))
                .collect(),
            FeatureKind::Capability => feature
                .required_capabilities
                .iter()
                .map(|c| c.java_api.as_str())
                .filter(|api| api.starts_with("net/neoforged/"))
                .map(simple_name)
                .collect(),
            _ => Vec::new(),
        };
        for name in names {
            known.entry(name).or_default().extend(hints.iter().cloned());
        }
    }
    known
}

/// Compares the IR's hook hints with the porter's `events` table.
///
/// A row is compared with the IR's hints for the same name. When the IR has
/// no feature for the name but has one for an event nested in it, the row's
/// hooks are compared with those. A row the IR knows nothing about is
/// `porter_only`; a NeoForge handler the table has no row for is
/// `not_scanned`.
pub fn check_events(ir: &JavaHorizonIr, rows: &[EventRow]) -> EventsCheck {
    let known = ir_names(ir);
    let mut names = Vec::new();
    let mut covered: BTreeSet<&str> = BTreeSet::new();
    for row in rows {
        covered.insert(row.name.as_str());
        let prefix = format!("{}.", row.name);
        let inner: BTreeSet<String> = known
            .iter()
            .filter(|(name, _)| name.starts_with(&prefix))
            .flat_map(|(_, hooks)| hooks.iter().cloned())
            .collect();
        let inner_known = known.keys().any(|name| name.starts_with(&prefix));
        let porter_hooks: BTreeSet<&String> = row.answer.hooks().iter().collect();
        let exact = known.get(&row.name);
        let (verdict, hooks) = match (exact, &row.answer) {
            (Some(hooks), Answer::Hooked(_)) => {
                let same = hooks.len() == porter_hooks.len()
                    && hooks.iter().all(|h| porter_hooks.contains(h));
                (if same { EventVerdict::Agree } else { EventVerdict::Differ }, hooks.clone())
            }
            (Some(hooks), _) => (
                if hooks.is_empty() { EventVerdict::Agree } else { EventVerdict::Differ },
                hooks.clone(),
            ),
            (None, Answer::Hooked(_) | Answer::Phase(_) | Answer::Noted(_) | Answer::Data(_))
                if inner_known =>
            {
                let inside = inner.iter().all(|h| porter_hooks.contains(h));
                (if inside { EventVerdict::Agree } else { EventVerdict::Differ }, inner)
            }
            (None, _) => (EventVerdict::PorterOnly, BTreeSet::new()),
        };
        names.push(EventComparison {
            name: row.name.clone(),
            ir_hooks: hooks.into_iter().collect(),
            porter: Some(row.answer.clone()),
            under: row.under.clone(),
            verdict,
        });
    }
    for (name, hooks) in &known {
        let prefix = format!("{name}.");
        let by_outer = covered.iter().any(|row| prefix.starts_with(&format!("{row}.")));
        if covered.contains(name.as_str()) || by_outer {
            continue;
        }
        names.push(EventComparison {
            name: name.clone(),
            ir_hooks: hooks.iter().cloned().collect(),
            porter: None,
            under: None,
            verdict: EventVerdict::NotScanned,
        });
    }
    let count = |verdict: EventVerdict| names.iter().filter(|n| n.verdict == verdict).count();
    EventsCheck {
        agree: count(EventVerdict::Agree),
        differ: count(EventVerdict::Differ),
        porter_only: count(EventVerdict::PorterOnly),
        not_scanned: count(EventVerdict::NotScanned),
        names,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Generator, HookHint, IrDependency, IrUncertainty, RequiredCapability, SourceLocation, SourceMod, Totals, IR_VERSION};
    use crate::metadata::Side;

    /// A directory that is removed when the test ends. Every call makes a
    /// directory of its own, so tests that run at the same time do not share
    /// one.
    struct Temp(PathBuf);

    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    impl Temp {
        fn new(name: &str) -> Self {
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("j2h-carry-{}-{name}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn write(&self, rel: &str, text: &str) {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().expect("a parent")).expect("create dirs");
            fs::write(path, text).expect("write");
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn content(kind: FeatureKind, name: &str, files: &[&str]) -> Feature {
        let mut feature = Feature::new(kind, Category::Content, name);
        for file in files {
            feature.touch(SourceLocation {
                file: (*file).to_owned(),
                class: None,
                member: None,
                line: None,
            });
        }
        feature
    }

    fn handler(event: &str, hints: &[&str]) -> Feature {
        let mut feature = Feature::new(FeatureKind::EventHandler, Category::Gameplay, event);
        feature.events.push(event.to_owned());
        feature.required_capabilities.push(RequiredCapability {
            capability: "event".to_owned(),
            need: "run code".to_owned(),
            java_api: event.to_owned(),
            hook_hints: hints
                .iter()
                .map(|h| HookHint::official(*h, ""))
                .collect(),
        });
        feature
    }

    fn ir(features: Vec<Feature>) -> JavaHorizonIr {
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
                java_bytecode: None,
                java_release: None,
                side: Side::Both,
                classes: 0,
                resources: BTreeMap::new(),
                refused_paths: Vec::new(),
            },
            features,
            dependencies: Vec::<IrDependency>::new(),
            uncertainties: Vec::<IrUncertainty>::new(),
            totals: Totals::default(),
        };
        ir.recount();
        ir
    }

    fn status(check: &CarryCheck, id: &str) -> CarryStatus {
        check
            .features
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id} is not in the check"))
            .status
    }

    const REPORT: &str = r#"{
      "copied": 9,
      "recipes_upgraded": 1,
      "recipes_kept": ["ruby_custom.json"],
      "recipes_unregistered": ["ruby_crate.json"],
      "blocks": {"ruby_block": "minecraft:stone"},
      "differences": {"ruby_block": ["the template has no open state"]},
      "blocks_unknown": {"ruby_crate": "no template for properties [facing, locked]"},
      "items": 1,
      "unreadable": {"data/ns/worldgen/feature/broken.json": "a carver of a type written in Java"}
    }"#;

    fn porter_output() -> PorterOutput {
        let dir = Temp::new("output");
        for path in [
            "assets/ns/blockstates/ruby_block.json",
            "assets/ns/blockstates/ruby_crate.json",
            "assets/ns/items/ruby.json",
            "data/ns/horizon/block/ruby_block.json",
            "data/ns/horizon/item/ruby.json",
            "data/ns/recipe/ruby_block.json",
            "data/ns/recipe/ruby_custom.json",
            "data/ns/loot_table/blocks/ruby_block.json",
            "data/ns/tags/block/ruby_blocks.json",
            "data/ns/horizon/creative_tab/ruby.json",
        ] {
            dir.write(&format!("carry/{path}"), "{}");
        }
        dir.write("outside/data/ns/worldgen/feature/broken.json", "{}");
        dir.write("carry-report.json", REPORT);
        dir.write(
            "check.json",
            r#"{"mod_id":"ns","verdict":"partly","summary":"1 block, 1 item port","ports":["1 block"],"skipped":["1 block with no vanilla block to copy (left out)"]}"#,
        );
        PorterOutput::read(&dir.0).expect("read the porter output")
    }

    fn features() -> Vec<Feature> {
        vec![
            content(FeatureKind::Block, "ns:ruby_block", &["assets/ns/blockstates/ruby_block.json"]),
            content(FeatureKind::Block, "ns:ruby_crate", &["assets/ns/blockstates/ruby_crate.json"]),
            content(FeatureKind::Item, "ns:ruby", &["assets/ns/items/ruby.json"]),
            content(FeatureKind::Item, "ns:ruby_block", &["assets/ns/items/ruby_block.json"]),
            content(FeatureKind::Item, "ns:ruby_crate", &["assets/ns/items/ruby_crate.json"]),
            content(FeatureKind::Recipe, "ns:ruby_block", &["data/ns/recipe/ruby_block.json"]),
            content(FeatureKind::Recipe, "ns:ruby_custom", &["data/ns/recipe/ruby_custom.json"]),
            content(FeatureKind::Recipe, "ns:ruby_crate", &["data/ns/recipe/ruby_crate.json"]),
            content(FeatureKind::LootTable, "ns:blocks/ruby_block", &["data/ns/loot_table/blocks/ruby_block.json"]),
            content(FeatureKind::LootTable, "ns:blocks/old", &["data/ns/loot_tables/blocks/old.json"]),
            content(FeatureKind::Tag, "ns:block/ruby_blocks", &["data/ns/tags/block/ruby_blocks.json"]),
            content(FeatureKind::Tag, "ns:block/ruby_ores", &["data/ns/tags/block/ruby_ores.json"]),
            content(FeatureKind::Worldgen, "ns:feature/broken", &["data/ns/worldgen/feature/broken.json"]),
            content(FeatureKind::Block, "ns:code_block", &[]),
        ]
    }

    #[test]
    fn every_content_feature_gets_a_status() {
        let check = check(&ir(features()), &porter_output());
        assert_eq!(check.totals.features, 14);
        assert_eq!(status(&check, "block:ns:ruby_block"), CarryStatus::Declared);
        assert_eq!(status(&check, "block:ns:ruby_crate"), CarryStatus::LeftOut);
        assert_eq!(status(&check, "item:ns:ruby"), CarryStatus::Declared);
        assert_eq!(status(&check, "item:ns:ruby_block"), CarryStatus::Implied);
        assert_eq!(status(&check, "item:ns:ruby_crate"), CarryStatus::LeftOut);
        assert_eq!(status(&check, "recipe:ns:ruby_block"), CarryStatus::Carried);
        assert_eq!(status(&check, "recipe:ns:ruby_custom"), CarryStatus::Kept);
        assert_eq!(status(&check, "recipe:ns:ruby_crate"), CarryStatus::LeftOut);
        assert_eq!(status(&check, "loot_table:ns:blocks/ruby_block"), CarryStatus::Carried);
        assert_eq!(status(&check, "loot_table:ns:blocks/old"), CarryStatus::Missing);
        assert_eq!(status(&check, "tag:ns:block/ruby_blocks"), CarryStatus::Carried);
        assert_eq!(status(&check, "tag:ns:block/ruby_ores"), CarryStatus::Missing);
        assert_eq!(status(&check, "worldgen:ns:feature/broken"), CarryStatus::LeftOut);
        assert_eq!(status(&check, "block:ns:code_block"), CarryStatus::CodeOnly);
    }

    #[test]
    fn a_declared_block_keeps_its_template_and_differences() {
        let check = check(&ir(features()), &porter_output());
        let block = check
            .features
            .iter()
            .find(|f| f.id == "block:ns:ruby_block")
            .expect("the block");
        assert_eq!(block.declaration.as_deref(), Some("data/ns/horizon/block/ruby_block.json"));
        assert_eq!(block.template.as_deref(), Some("minecraft:stone"));
        assert_eq!(block.differences, ["the template has no open state"]);
        assert_eq!(block.files[0].place, FilePlace::Carry);
    }

    #[test]
    fn the_reasons_are_the_porters() {
        let check = check(&ir(features()), &porter_output());
        let reason = |id: &str| {
            check
                .features
                .iter()
                .find(|f| f.id == id)
                .and_then(|f| f.reason.clone())
                .unwrap_or_default()
        };
        assert_eq!(reason("block:ns:ruby_crate"), "no template for properties [facing, locked]");
        assert_eq!(
            reason("worldgen:ns:feature/broken"),
            "a carver of a type written in Java"
        );
        assert!(reason("recipe:ns:ruby_custom").contains("no Horizon form"));
        assert!(reason("recipe:ns:ruby_crate").contains("did not declare"));
        assert_eq!(
            reason("item:ns:ruby_crate"),
            "its block was left out: no template for properties [facing, locked]"
        );
    }

    #[test]
    fn a_renamed_folder_is_found_under_its_new_name() {
        let dir = Temp::new("renamed");
        dir.write("carry/data/ns/loot_table/blocks/old.json", "{}");
        dir.write("carry-report.json", "{}");
        let porter = PorterOutput::read(&dir.0).expect("read");
        let check = check(
            &ir(vec![content(
                FeatureKind::LootTable,
                "ns:blocks/old",
                &["data/ns/loot_tables/blocks/old.json"],
            )]),
            &porter,
        );
        assert_eq!(check.features[0].status, CarryStatus::Carried);
        assert_eq!(
            check.features[0].files[0].carried_as.as_deref(),
            Some("data/ns/loot_table/blocks/old.json")
        );
        assert_eq!(
            renamed_in_1_21("data/c/tags/items/a.json").as_deref(),
            Some("data/c/tags/item/a.json")
        );
        assert_eq!(renamed_in_1_21("assets/ns/items/a.json"), None);
        assert_eq!(renamed_in_1_21("data/ns/recipe/a.json"), None);
    }

    #[test]
    fn missing_features_make_the_check_incomplete() {
        let check = check(&ir(features()), &porter_output());
        assert_eq!(check.totals.missing, 2);
        assert_eq!(check.totals.refused, 0);
        assert!(!check.complete);
        assert_eq!(check.porter.as_ref().map(|p| p.verdict.as_str()), Some("partly"));
        assert_eq!(check.totals.files_in_carry, 10);
        assert_eq!(check.totals.declarations, 2);
    }

    #[test]
    fn a_complete_result_has_no_missing_feature() {
        let kept: Vec<Feature> = features()
            .into_iter()
            .filter(|f| f.name != "ns:block/ruby_ores" && f.name != "ns:blocks/old")
            .collect();
        let check = check(&ir(kept), &porter_output());
        assert_eq!(check.totals.missing, 0);
        assert!(check.complete);
    }

    #[test]
    fn declarations_no_feature_explains_are_listed() {
        let check = check(&ir(features()), &porter_output());
        assert_eq!(check.unexpected, ["data/ns/horizon/creative_tab/ruby.json"]);
        assert_eq!(check.totals.unexpected, 1);
    }

    #[test]
    fn a_refused_mod_carries_nothing_and_says_why() {
        let dir = Temp::new("refused");
        dir.write(
            "check.json",
            r#"{"mod_id":"ns","verdict":"no","summary":"Made for Minecraft 1.20 or older."}"#,
        );
        let porter = PorterOutput::read(&dir.0).expect("read");
        let check = check(&ir(features()), &porter);
        assert_eq!(check.totals.refused, 14);
        assert_eq!(check.totals.missing, 0);
        assert!(!check.complete);
        assert_eq!(status(&check, "block:ns:ruby_block"), CarryStatus::Refused);
        assert_eq!(
            check.features[0].reason.as_deref(),
            Some("Made for Minecraft 1.20 or older.")
        );
    }

    #[test]
    fn a_missing_directory_is_an_error() {
        let error = PorterOutput::read(Path::new("/nonexistent/porter-out")).expect_err("error");
        assert!(error.to_string().contains("/nonexistent/porter-out"), "{error}");
    }

    #[test]
    fn symbolic_links_are_not_followed() {
        let dir = Temp::new("links");
        dir.write("carry/real.json", "{}");
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.0.join("carry/real.json"), dir.0.join("carry/link.json"))
            .expect("link");
        let porter = PorterOutput::read(&dir.0).expect("read");
        assert_eq!(porter.carry.iter().map(String::as_str).collect::<Vec<_>>(), ["real.json"]);
    }

    const TABLE: &str = "\
1 mods; 1 listen to NeoForge events or use its capabilities.
6 names: 3 with a hook, 1 with another phase's, 0 noted as not quite one, 0 made data, 1 answered elsewhere in the mod API, 0 answered by the load phases, 0 that need no hook, 1 with none.

| Mods | NeoForge | Hooks | Used by |
|---:|---|---|---|
| 1 | `BlockEvent.BreakEvent` | `break_block` (as `BreakBlockEvent`) | neoforge_basic |
| 1 | `Capabilities.ItemHandler.BLOCK` | mod API: `mod_api::ITEMS` (as `Capabilities.Item.BLOCK`) | neoforge_basic |
| 2 | `PlayerInteractEvent` | other phase: `entity_interact`, `right_click_block`, `use_item` | first, second |
| 1 | `RegisterCommandsEvent` | `register_commands` | neoforge_basic |
| 1 | `RegisterPayloadHandlersEvent` | none | neoforge_basic |
| 1 | `ServerTickEvent.Post` | `server_tick` | neoforge_basic |

Not read as jars: broken.jar.
";

    #[test]
    fn the_events_table_is_read_row_by_row() {
        let rows = parse_events(TABLE);
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0].name, "BlockEvent.BreakEvent");
        assert_eq!(rows[0].answer, Answer::Hooked(vec!["break_block".to_owned()]));
        assert_eq!(rows[0].under.as_deref(), Some("BreakBlockEvent"));
        assert_eq!(rows[1].answer, Answer::Api("mod_api::ITEMS".to_owned()));
        assert_eq!(rows[1].under.as_deref(), Some("Capabilities.Item.BLOCK"));
        assert_eq!(
            rows[2].answer,
            Answer::Phase(vec![
                "entity_interact".to_owned(),
                "right_click_block".to_owned(),
                "use_item".to_owned(),
            ])
        );
        assert_eq!(rows[2].mods, 2);
        assert_eq!(rows[2].used_by, ["first", "second"]);
        assert_eq!(rows[4].answer, Answer::None);
        assert_eq!(rows[5].answer, Answer::Hooked(vec!["server_tick".to_owned()]));
    }

    #[test]
    fn every_answer_kind_is_read() {
        let table = "\
| Mods | NeoForge | Hooks | Used by |
|---:|---|---|---|
| 1 | `AEvent` | `a` | m |
| 1 | `BEvent` | not quite: `b` | m |
| 1 | `CEvent` | data: `c` | m |
| 1 | `DEvent` | load phases: the setup phase | m |
| 1 | `EEvent` | no hook: nothing to do | m |
";
        let rows = parse_events(table);
        assert_eq!(rows[1].answer, Answer::Noted(vec!["b".to_owned()]));
        assert_eq!(rows[2].answer, Answer::Data(vec!["c".to_owned()]));
        assert_eq!(rows[3].answer, Answer::Loading("the setup phase".to_owned()));
        assert_eq!(rows[4].answer, Answer::Unhooked("nothing to do".to_owned()));
        assert_eq!(rows[3].answer.describe(), "load phases: the setup phase");
    }

    fn neoforge_ir() -> JavaHorizonIr {
        let mut capability = Feature::new(
            FeatureKind::Capability,
            Category::Integration,
            "Capabilities",
        );
        capability.required_capabilities.push(RequiredCapability {
            capability: "capabilities".to_owned(),
            need: "read a field".to_owned(),
            java_api: "net/neoforged/neoforge/capabilities/Capabilities$ItemHandler.BLOCK".to_owned(),
            hook_hints: Vec::new(),
        });
        ir(vec![
            handler("net/neoforged/neoforge/event/level/BlockEvent$BreakEvent", &["break_block"]),
            handler("net/neoforged/neoforge/event/RegisterCommandsEvent", &["register_commands"]),
            handler("net/neoforged/neoforge/event/tick/ServerTickEvent$Post", &["server_tick"]),
            handler("net/neoforged/neoforge/event/entity/player/PlayerInteractEvent", &[]),
            handler("net/neoforged/neoforge/network/event/RegisterPayloadHandlersEvent", &[]),
            capability,
        ])
    }

    #[test]
    fn hints_and_porter_answers_agree() {
        let check = check_events(&neoforge_ir(), &parse_events(TABLE));
        assert_eq!(check.names.len(), 6);
        assert_eq!(check.agree, 6, "{:?}", check.names);
        assert_eq!((check.differ, check.porter_only, check.not_scanned), (0, 0, 0));
        assert_eq!(check.names[0].ir_hooks, ["break_block"]);
        assert_eq!(check.names[0].verdict, EventVerdict::Agree);
    }

    #[test]
    fn a_hint_the_porter_does_not_have_differs() {
        let mut ir = neoforge_ir();
        ir.features[1].required_capabilities[0].hook_hints =
            vec![HookHint::official("register_commands_v2", "")];
        let check = check_events(&ir, &parse_events(TABLE));
        assert_eq!(check.differ, 1);
        let row = check.names.iter().find(|n| n.name == "RegisterCommandsEvent").expect("row");
        assert_eq!(row.verdict, EventVerdict::Differ);
        assert_eq!(row.ir_hooks, ["register_commands_v2"]);
    }

    #[test]
    fn a_hook_for_a_name_the_porter_says_has_none_differs() {
        let mut ir = neoforge_ir();
        ir.features[4].required_capabilities[0].hook_hints =
            vec![HookHint::hand_written("register_payloads", "")];
        let check = check_events(&ir, &parse_events(TABLE));
        assert_eq!(check.differ, 1);
        let row = check
            .names
            .iter()
            .find(|n| n.name == "RegisterPayloadHandlersEvent")
            .expect("row");
        assert_eq!(row.verdict, EventVerdict::Differ);
    }

    #[test]
    fn an_inner_event_is_compared_with_the_row_of_its_parent() {
        let model = ir(vec![handler(
            "net/neoforged/neoforge/event/entity/player/PlayerInteractEvent$RightClickBlock",
            &["right_click_block"],
        )]);
        let check = check_events(&model, &parse_events(TABLE));
        let row = check.names.iter().find(|n| n.name == "PlayerInteractEvent").expect("row");
        assert_eq!(row.verdict, EventVerdict::Agree);
        assert_eq!(row.ir_hooks, ["right_click_block"]);

        // A hook the parent row does not list is a difference.
        let model = ir(vec![handler(
            "net/neoforged/neoforge/event/entity/player/PlayerInteractEvent$RightClickBlock",
            &["right_click_block", "left_click_empty"],
        )]);
        let check = check_events(&model, &parse_events(TABLE));
        let row = check.names.iter().find(|n| n.name == "PlayerInteractEvent").expect("row");
        assert_eq!(row.verdict, EventVerdict::Differ);
    }

    #[test]
    fn names_only_one_side_knows_are_told_apart() {
        let check = check_events(&ir(Vec::new()), &parse_events(TABLE));
        assert_eq!(check.porter_only, 6);
        assert_eq!(check.agree, 0);

        let ir = ir(vec![
            handler("net/neoforged/neoforge/event/level/BlockEvent$BreakEvent", &["break_block"]),
            handler("net/neoforged/neoforge/event/entity/player/PlayerInteractEvent", &[]),
        ]);
        let check = check_events(&ir, &parse_events(TABLE));
        assert_eq!(check.porter_only, 4);
        assert_eq!(check.agree, 2);
        assert_eq!(check.not_scanned, 0);

        // An empty table leaves every NeoForge handler unscanned.
        let check = check_events(&neoforge_ir(), &[]);
        assert_eq!(check.not_scanned, 6);
        assert_eq!(check.names[0].verdict, EventVerdict::NotScanned);
    }

    #[test]
    fn handlers_of_other_loaders_are_left_alone() {
        let ir = ir(vec![
            handler("net/minecraftforge/event/level/BlockEvent$BreakEvent", &["break_block"]),
            handler("net/fabricmc/fabric/api/event/lifecycle/v1/ServerTickEvents$EndTick", &["server_tick"]),
        ]);
        let check = check_events(&ir, &[]);
        assert!(check.names.is_empty());
    }

    #[test]
    fn the_result_serializes_as_json() {
        let carry = check(&ir(features()), &porter_output());
        let text = serde_json::to_string(&carry).expect("serialize");
        let value: serde_json::Value = serde_json::from_str(&text).expect("json");
        assert_eq!(value["mod_id"], "ns");
        assert_eq!(value["totals"]["missing"], 2);
        assert_eq!(value["features"][0]["status"], "declared");
        assert_eq!(value["features"][0]["files"][0]["place"], "carry");
        assert_eq!(value["complete"], false);

        let events = check_events(&neoforge_ir(), &parse_events(TABLE));
        let value: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&events).expect("serialize")).expect("json");
        assert_eq!(value["names"][0]["porter"]["kind"], "hooked");
        assert_eq!(value["names"][0]["verdict"], "agree");
    }
}
