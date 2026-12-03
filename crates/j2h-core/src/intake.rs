//! Module A: read a mod archive into what the later stages need.
//!
//! One pass over the archive yields the loader metadata, every class file, and
//! an inventory of the resource and data paths. Resource bytes are not kept in
//! memory: only their path, kind and size are recorded, and a stage that needs
//! the content reads it from the archive again.
//!
//! Entries whose path is unsafe are recorded in `refused_paths` and never
//! read, so nothing is ever written to disk from an archive.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::analysis::{self, Analysis, Input};
use crate::archive::{Archive, ArchiveError, Limits, is_safe_path, sha256_file};
use crate::metadata::{self, MetadataError, ModMetadata};

#[derive(Debug)]
pub enum IntakeError {
    Archive(ArchiveError),
    Metadata(MetadataError),
}

impl fmt::Display for IntakeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Archive(e) => write!(f, "{e}"),
            Self::Metadata(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for IntakeError {}

impl From<ArchiveError> for IntakeError {
    fn from(e: ArchiveError) -> Self {
        Self::Archive(e)
    }
}

impl From<MetadataError> for IntakeError {
    fn from(e: MetadataError) -> Self {
        Self::Metadata(e)
    }
}

/// A class file, with the archive path it came from.
#[derive(Debug, Clone)]
pub struct ClassEntry {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// Where a resource sits in the mod's namespace layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceRoot {
    Assets,
    Data,
    /// Root files and `META-INF`.
    Other,
}

/// What a resource is, by its path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    Blockstate,
    BlockModel,
    ItemModel,
    /// `assets/<ns>/items/<name>.json` (the 1.21.4+ item model definition).
    ItemDefinition,
    Lang,
    Texture,
    /// `assets/<ns>/sounds.json`.
    Sounds,
    Sound,
    Font,
    Particle,
    Shader,
    OtherAsset,
    Recipe,
    LootTable,
    Tag,
    Advancement,
    Worldgen,
    Structure,
    Dimension,
    DimensionType,
    BiomeModifier,
    DamageType,
    Predicate,
    ItemModifier,
    Function,
    /// A Forge or NeoForge global loot modifier.
    LootModifier,
    OtherData,
    MixinConfig,
    Refmap,
    AccessWidener,
    AccessTransformer,
    Service,
    PackMeta,
    Manifest,
    License,
    NestedJar,
    ModuleInfo,
    Other,
}

impl ResourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blockstate => "blockstate",
            Self::BlockModel => "block_model",
            Self::ItemModel => "item_model",
            Self::ItemDefinition => "item_definition",
            Self::Lang => "lang",
            Self::Texture => "texture",
            Self::Sounds => "sounds",
            Self::Sound => "sound",
            Self::Font => "font",
            Self::Particle => "particle",
            Self::Shader => "shader",
            Self::OtherAsset => "other_asset",
            Self::Recipe => "recipe",
            Self::LootTable => "loot_table",
            Self::Tag => "tag",
            Self::Advancement => "advancement",
            Self::Worldgen => "worldgen",
            Self::Structure => "structure",
            Self::Dimension => "dimension",
            Self::DimensionType => "dimension_type",
            Self::BiomeModifier => "biome_modifier",
            Self::DamageType => "damage_type",
            Self::Predicate => "predicate",
            Self::ItemModifier => "item_modifier",
            Self::Function => "function",
            Self::LootModifier => "loot_modifier",
            Self::OtherData => "other_data",
            Self::MixinConfig => "mixin_config",
            Self::Refmap => "refmap",
            Self::AccessWidener => "access_widener",
            Self::AccessTransformer => "access_transformer",
            Self::Service => "service",
            Self::PackMeta => "pack_meta",
            Self::Manifest => "manifest",
            Self::License => "license",
            Self::NestedJar => "nested_jar",
            Self::ModuleInfo => "module_info",
            Self::Other => "other",
        }
    }
}

/// One non-class entry of the archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceEntry {
    pub path: String,
    pub root: ResourceRoot,
    /// The namespace directory (`assets/<ns>/...`, `data/<ns>/...`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub kind: ResourceKind,
    /// The path below the namespace directory, e.g. `tags/block/ores.json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relative: Option<String>,
    /// The size the archive declares.
    pub size: u64,
}

impl ResourceEntry {
    /// The resource name without the directory or the extension:
    /// `assets/ns/blockstates/ruby_block.json` gives `ruby_block`.
    pub fn name(&self) -> &str {
        let file = self.path.rsplit('/').next().unwrap_or(&self.path);
        file.rsplit_once('.').map_or(file, |(stem, _)| stem)
    }
}

fn classify(path: &str) -> (ResourceRoot, Option<String>, ResourceKind, Option<String>) {
    let parts: Vec<&str> = path.split('/').collect();
    if let Some(rest) = path.strip_prefix("assets/") {
        if let Some((ns, rel)) = rest.split_once('/') {
            let kind = match rel.split('/').next().unwrap_or("") {
                "blockstates" => ResourceKind::Blockstate,
                "models" => match rel.split('/').nth(1).unwrap_or("") {
                    "block" => ResourceKind::BlockModel,
                    "item" => ResourceKind::ItemModel,
                    _ => ResourceKind::OtherAsset,
                },
                "items" => ResourceKind::ItemDefinition,
                "lang" => ResourceKind::Lang,
                "textures" => ResourceKind::Texture,
                "sounds" => ResourceKind::Sound,
                "fonts" => ResourceKind::Font,
                "particles" => ResourceKind::Particle,
                "shaders" => ResourceKind::Shader,
                _ => ResourceKind::OtherAsset,
            };
            let kind = if rel == "sounds.json" {
                ResourceKind::Sounds
            } else {
                kind
            };
            return (
                ResourceRoot::Assets,
                Some(ns.to_owned()),
                kind,
                Some(rel.to_owned()),
            );
        }
    }
    if let Some(rest) = path.strip_prefix("data/") {
        if let Some((ns, rel)) = rest.split_once('/') {
            let mut segments = rel.split('/');
            let first = segments.next().unwrap_or("");
            let second = segments.next().unwrap_or("");
            let kind = match first {
                // 1.21 renamed these directories to the singular.
                "recipe" | "recipes" => ResourceKind::Recipe,
                "loot_table" | "loot_tables" => ResourceKind::LootTable,
                "tags" => ResourceKind::Tag,
                "advancement" | "advancements" => ResourceKind::Advancement,
                "worldgen" => ResourceKind::Worldgen,
                "structure" | "structures" => ResourceKind::Structure,
                "dimension" => ResourceKind::Dimension,
                "dimension_type" => ResourceKind::DimensionType,
                "damage_type" => ResourceKind::DamageType,
                "predicate" | "predicates" => ResourceKind::Predicate,
                "item_modifier" | "item_modifiers" => ResourceKind::ItemModifier,
                "function" | "functions" => ResourceKind::Function,
                "loot_modifiers" | "loot_modifier" => ResourceKind::LootModifier,
                // `data/<ns>/neoforge/biome_modifier/...` and the Forge spelling.
                "neoforge" | "forge" if second == "biome_modifier" => {
                    ResourceKind::BiomeModifier
                }
                _ => ResourceKind::OtherData,
            };
            return (
                ResourceRoot::Data,
                Some(ns.to_owned()),
                kind,
                Some(rel.to_owned()),
            );
        }
    }
    let file = parts.last().copied().unwrap_or("");
    let lower = file.to_ascii_lowercase();
    let kind = if lower.ends_with("-refmap.json") || lower.ends_with("_refmap.json") {
        ResourceKind::Refmap
    } else if lower.ends_with(".mixins.json")
        || lower.ends_with(".mixin.json")
        || lower.ends_with(".mixins.toml")
    {
        ResourceKind::MixinConfig
    } else if lower.ends_with(".classtweaker") || lower.ends_with(".accesswidener") {
        ResourceKind::AccessWidener
    } else if lower == "accesstransformer.cfg" || lower.ends_with("_at.cfg") {
        ResourceKind::AccessTransformer
    } else if lower == "pack.mcmeta" {
        ResourceKind::PackMeta
    } else if lower == "manifest.mf" {
        ResourceKind::Manifest
    } else if lower == "module-info.class" {
        ResourceKind::ModuleInfo
    } else if lower.ends_with(".jar") {
        ResourceKind::NestedJar
    } else if parts.len() >= 3
        && parts[0] == "META-INF"
        && parts[1] == "services"
    {
        ResourceKind::Service
    } else if lower.starts_with("license")
        || lower.starts_with("licence")
        || lower == "copying"
        || lower == "notice"
    {
        ResourceKind::License
    } else {
        ResourceKind::Other
    };
    (ResourceRoot::Other, None, kind, None)
}

/// A mod archive after intake.
#[derive(Debug, Clone)]
pub struct LoadedMod {
    pub path: PathBuf,
    /// SHA-256 of the archive file.
    pub sha256: String,
    pub metadata: ModMetadata,
    pub classes: Vec<ClassEntry>,
    pub resources: Vec<ResourceEntry>,
    /// Entries whose path was unsafe. Recorded, never read.
    pub refused_paths: Vec<String>,
}

impl LoadedMod {
    pub fn open(path: &Path, limits: Limits) -> Result<Self, IntakeError> {
        let sha256 = sha256_file(path)?;
        let mut archive = Archive::open(path, limits)?;
        let metadata = metadata::read(&mut archive)?;
        let entries = archive.entries();
        let mut classes = Vec::new();
        let mut resources = Vec::new();
        let mut refused_paths = Vec::new();
        for entry in entries {
            if entry.is_dir {
                continue;
            }
            if !is_safe_path(&entry.name) {
                refused_paths.push(entry.name);
                continue;
            }
            if entry.name.ends_with(".class") {
                let bytes = archive.read(&entry.name, limits.max_entry)?;
                classes.push(ClassEntry {
                    path: entry.name,
                    bytes,
                });
            } else {
                let (root, namespace, kind, relative) = classify(&entry.name);
                resources.push(ResourceEntry {
                    path: entry.name,
                    root,
                    namespace,
                    kind,
                    relative,
                    size: entry.declared_size,
                });
            }
        }
        classes.sort_by(|a, b| a.path.cmp(&b.path));
        resources.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Self {
            path: path.to_path_buf(),
            sha256,
            metadata,
            classes,
            resources,
            refused_paths,
        })
    }

    /// The mod's class files as analyzer inputs.
    pub fn inputs(&self) -> Vec<Input<'_>> {
        self.classes
            .iter()
            .map(|c| Input {
                name: &c.path,
                bytes: &c.bytes,
            })
            .collect()
    }

    /// Runs the bytecode analyzer over the mod, with the classes of its
    /// dependency jars available for resolving what the mod's own bytecode
    /// leaves out.
    pub fn analyze(&self, deps: &[Input<'_>]) -> Analysis {
        let mut analysis = analysis::analyze(&self.inputs(), deps);
        analysis::resolve_entrypoints(&mut analysis, &self.metadata.entrypoints);
        // The mixin configs named by the metadata and by the manifest.
        let limits = Limits::default();
        let mut configs = Vec::new();
        for config in &self.metadata.mixins {
            if let Ok(text) = self.read_resource_text(&config.config, limits) {
                configs.push((config.config.clone(), text));
            } else {
                analysis.uncertainties.push(analysis::Uncertainty {
                    kind: "mixin_config_missing".to_owned(),
                    subject: config.config.clone(),
                    message: format!(
                        "the mod names the mixin config {} but the jar does not contain it",
                        config.config
                    ),
                });
            }
        }
        // A config present in the jar but not named is still read: it tells
        // which mixin classes apply.
        for resource in self.resources_of(ResourceKind::MixinConfig) {
            if configs.iter().any(|(path, _)| path == &resource.path) {
                continue;
            }
            if let Ok(text) = self.read_resource_text(&resource.path, limits) {
                configs.push((resource.path.clone(), text));
            }
        }
        analysis::check_mixin_configs(&mut analysis, &configs);
        analysis
    }

    /// The namespaces the mod's assets and data use.
    pub fn namespaces(&self) -> BTreeSet<String> {
        self.resources
            .iter()
            .filter_map(|r| r.namespace.clone())
            .collect()
    }

    pub fn resources_of(&self, kind: ResourceKind) -> impl Iterator<Item = &ResourceEntry> {
        self.resources.iter().filter(move |r| r.kind == kind)
    }

    /// How many resources there are of each kind.
    pub fn resource_counts(&self) -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for r in &self.resources {
            *counts.entry(r.kind.as_str()).or_insert(0) += 1;
        }
        counts
    }

    /// Reads one resource's bytes from the archive.
    pub fn read_resource(&self, path: &str, limits: Limits) -> Result<Vec<u8>, IntakeError> {
        let mut archive = Archive::open(&self.path, limits)?;
        Ok(archive.read(path, limits.max_entry)?)
    }

    /// Reads one resource as UTF-8 text, under the text ceiling.
    pub fn read_resource_text(&self, path: &str, limits: Limits) -> Result<String, IntakeError> {
        let mut archive = Archive::open(&self.path, limits)?;
        Ok(archive.read_text(path)?)
    }
}

/// The class files of a dependency jar. Dependency classes are never
/// analyzed: they are only there so the analyzer can read what a mod's own
/// bytecode does not carry.
pub fn read_classes(path: &Path, limits: Limits) -> Result<Vec<ClassEntry>, IntakeError> {
    let mut archive = Archive::open(path, limits)?;
    let names = archive.file_names();
    let mut out = Vec::new();
    for name in names {
        if name.ends_with(".class") && is_safe_path(&name) {
            let bytes = archive.read(&name, limits.max_entry)?;
            out.push(ClassEntry { path: name, bytes });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_of(path: &str) -> ResourceKind {
        classify(path).2
    }

    #[test]
    fn classifies_assets() {
        assert_eq!(kind_of("assets/ns/blockstates/a.json"), ResourceKind::Blockstate);
        assert_eq!(kind_of("assets/ns/models/block/a.json"), ResourceKind::BlockModel);
        assert_eq!(kind_of("assets/ns/models/item/a.json"), ResourceKind::ItemModel);
        assert_eq!(kind_of("assets/ns/items/a.json"), ResourceKind::ItemDefinition);
        assert_eq!(kind_of("assets/ns/lang/en_us.json"), ResourceKind::Lang);
        assert_eq!(kind_of("assets/ns/textures/block/a.png"), ResourceKind::Texture);
        assert_eq!(kind_of("assets/ns/sounds.json"), ResourceKind::Sounds);
        assert_eq!(kind_of("assets/ns/sounds/a.ogg"), ResourceKind::Sound);
        assert_eq!(kind_of("assets/ns/shaders/core/a.json"), ResourceKind::Shader);
        let (root, ns, _, rel) = classify("assets/ns/textures/block/a.png");
        assert_eq!(root, ResourceRoot::Assets);
        assert_eq!(ns.as_deref(), Some("ns"));
        assert_eq!(rel.as_deref(), Some("textures/block/a.png"));
    }

    #[test]
    fn classifies_data_in_both_spellings() {
        assert_eq!(kind_of("data/ns/recipe/a.json"), ResourceKind::Recipe);
        assert_eq!(kind_of("data/ns/recipes/a.json"), ResourceKind::Recipe);
        assert_eq!(kind_of("data/ns/loot_table/blocks/a.json"), ResourceKind::LootTable);
        assert_eq!(kind_of("data/ns/loot_tables/blocks/a.json"), ResourceKind::LootTable);
        assert_eq!(kind_of("data/ns/tags/block/a.json"), ResourceKind::Tag);
        assert_eq!(kind_of("data/ns/advancements/a.json"), ResourceKind::Advancement);
        assert_eq!(kind_of("data/ns/worldgen/feature/a.json"), ResourceKind::Worldgen);
        assert_eq!(kind_of("data/ns/structures/a.nbt"), ResourceKind::Structure);
        assert_eq!(kind_of("data/ns/neoforge/biome_modifier/a.json"), ResourceKind::BiomeModifier);
        assert_eq!(kind_of("data/ns/loot_modifiers/a.json"), ResourceKind::LootModifier);
        // `neoforge` as a directory is only a biome modifier when it says so.
        assert_eq!(kind_of("data/ns/neoforge/other/a.json"), ResourceKind::OtherData);
        let (root, ns, _, _) = classify("data/minecraft/tags/block/mineable/pickaxe.json");
        assert_eq!(root, ResourceRoot::Data);
        assert_eq!(ns.as_deref(), Some("minecraft"));
    }

    #[test]
    fn classifies_root_and_meta_inf() {
        assert_eq!(kind_of("ns.mixins.json"), ResourceKind::MixinConfig);
        assert_eq!(kind_of("ns-refmap.json"), ResourceKind::Refmap);
        assert_eq!(kind_of("ns.classtweaker"), ResourceKind::AccessWidener);
        assert_eq!(kind_of("META-INF/accesstransformer.cfg"), ResourceKind::AccessTransformer);
        assert_eq!(kind_of("pack.mcmeta"), ResourceKind::PackMeta);
        assert_eq!(kind_of("META-INF/MANIFEST.MF"), ResourceKind::Manifest);
        assert_eq!(kind_of("META-INF/services/java.lang.Runnable"), ResourceKind::Service);
        assert_eq!(kind_of("META-INF/jars/inner.jar"), ResourceKind::NestedJar);
        assert_eq!(kind_of("LICENSE"), ResourceKind::License);
        assert_eq!(kind_of("fabric.mod.json"), ResourceKind::Other);
    }

    #[test]
    fn resource_names() {
        let (root, ns, kind, rel) = classify("assets/ns/blockstates/ruby_block.json");
        let entry = ResourceEntry {
            path: "assets/ns/blockstates/ruby_block.json".to_owned(),
            root,
            namespace: ns,
            kind,
            relative: rel,
            size: 0,
        };
        assert_eq!(entry.name(), "ruby_block");
    }
}
