//! Module A (part 2): mod metadata and loader detection.
//!
//! Reads the metadata files of the four Java modding ecosystems without
//! executing anything:
//!
//! | File | Loader |
//! | --- | --- |
//! | `quilt.mod.json` | Quilt (may also carry `fabric.mod.json`) |
//! | `fabric.mod.json` | Fabric |
//! | `META-INF/neoforge.mods.toml` | NeoForge |
//! | `META-INF/mods.toml` | Forge |
//! | `META-INF/MANIFEST.MF`, `mcmod.info` | Forge / NeoForge extras, legacy Forge |
//!
//! Every loader states its dependencies differently; [`Dependency`] normalises
//! them without losing the declared range, side or ordering.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::archive::Archive;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    Fabric,
    Quilt,
    Forge,
    NeoForge,
    #[default]
    Unknown,
}

impl Loader {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fabric => "fabric",
            Self::Quilt => "quilt",
            Self::Forge => "forge",
            Self::NeoForge => "neoforge",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DepKind {
    Required,
    Optional,
    /// Fabric `suggests`.
    Suggested,
    Incompatible,
    /// Fabric `breaks`, NeoForge/Forge `discouraged`.
    Discouraged,
    /// Declared only to order loading.
    LoadBefore,
}

impl DepKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::Optional => "optional",
            Self::Suggested => "suggested",
            Self::Incompatible => "incompatible",
            Self::Discouraged => "discouraged",
            Self::LoadBefore => "load_before",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Client,
    Server,
    Both,
    #[default]
    Unknown,
}

impl Side {
    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "client" | "CLIENT" => Self::Client,
            "server" | "SERVER" => Self::Server,
            "*" | "both" | "BOTH" => Self::Both,
            _ => Self::Unknown,
        }
    }

    pub fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unknown, x) | (x, Self::Unknown) => x,
            (a, b) if a == b => a,
            _ => Self::Both,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dependency {
    pub id: String,
    pub kind: DepKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_range: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ordering: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Dependency {
    fn new(id: impl Into<String>, kind: DepKind) -> Self {
        Self {
            id: id.into(),
            kind,
            version_range: None,
            side: None,
            ordering: None,
            reason: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entrypoint {
    pub name: String,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    pub side: Side,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixinConfig {
    pub config: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
}

/// Another mod declared by the same metadata file (a `mods.toml` may hold several).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModEntry {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModMetadata {
    pub loader: Loader,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub contact: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub environment: Side,
    /// The Minecraft version requirement as the mod declares it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minecraft: Option<String>,
    /// The Java version requirement as the mod declares it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java: Option<String>,
    /// The language loader version (`loaderVersion` of a `mods.toml`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loader_version: Option<String>,
    /// The version requirement on the mod loader itself (`forge`, `neoforge`,
    /// `fabricloader`, `quilt_loader`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform_version: Option<String>,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    #[serde(default)]
    pub entrypoints: Vec<Entrypoint>,
    #[serde(default)]
    pub mixins: Vec<MixinConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_widener: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_transformer: Option<String>,
    /// Jars nested in the mod jar (`jars` / `META-INF/jars`).
    #[serde(default)]
    pub nested_jars: Vec<String>,
    #[serde(default)]
    pub provides: Vec<String>,
    #[serde(default)]
    pub additional_mods: Vec<ModEntry>,
    /// The metadata files this record was read from.
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub enum MetadataError {
    Json { file: String, message: String },
    Toml { file: String, message: String },
}

impl std::fmt::Display for MetadataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json { file, message } => write!(f, "{file}: {message}"),
            Self::Toml { file, message } => write!(f, "{file}: {message}"),
        }
    }
}

impl std::error::Error for MetadataError {}

fn json_error(file: &str, e: serde_json::Error) -> MetadataError {
    MetadataError::Json {
        file: file.to_owned(),
        message: e.to_string(),
    }
}

fn opt_string(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Fabric's `license`: a string or a list of strings.
fn license_of(v: &Value) -> Option<String> {
    match v.get("license")? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Array(list) => {
            let parts: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
            (!parts.is_empty()).then(|| parts.join(" OR "))
        }
        _ => None,
    }
}

/// Fabric's `authors`: strings or `{ "name": ... }` objects.
fn authors_of(v: &Value) -> Vec<String> {
    match v.get("authors") {
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|a| {
                a.as_str()
                    .map(str::to_owned)
                    .or_else(|| opt_string(a, "name"))
            })
            .collect(),
        Some(Value::String(s)) => vec![s.clone()],
        _ => Vec::new(),
    }
}

fn contact_of(v: &Value) -> BTreeMap<String, String> {
    v.get("contact")
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .filter_map(|(k, val)| val.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

/// A Fabric version requirement: a string, or a list of alternatives.
fn requirement(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(list) => {
            let parts: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
            (!parts.is_empty()).then(|| parts.join(" || "))
        }
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn mixin_list(v: Option<&Value>) -> Vec<MixinConfig> {
    let Some(Value::Array(list)) = v else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|m| match m {
            Value::String(s) => Some(MixinConfig {
                config: s.clone(),
                environment: None,
            }),
            Value::Object(_) => Some(MixinConfig {
                config: opt_string(m, "config")?,
                environment: opt_string(m, "environment"),
            }),
            _ => None,
        })
        .collect()
}

fn entrypoints_of(v: Option<&Value>) -> Vec<Entrypoint> {
    let Some(Value::Object(map)) = v else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, list) in map {
        let side = match name.as_str() {
            "client" | "client_init" | "client_early" => Side::Client,
            "server" | "server_init" | "server_early" => Side::Server,
            _ => Side::Both,
        };
        let Some(Value::Array(items)) = Some(list) else {
            continue;
        };
        for item in items {
            match item {
                Value::String(s) => out.push(Entrypoint {
                    name: name.clone(),
                    value: s.clone(),
                    adapter: None,
                    side,
                }),
                Value::Object(_) => {
                    if let Some(value) = opt_string(item, "value") {
                        out.push(Entrypoint {
                            name: name.clone(),
                            value,
                            adapter: opt_string(item, "adapter"),
                            side,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    out
}

fn nested_jars_of(v: Option<&Value>) -> Vec<String> {
    let Some(Value::Array(list)) = v else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|j| opt_string(j, "file").or_else(|| j.as_str().map(str::to_owned)))
        .collect()
}

const LOADER_IDS: [&str; 6] = [
    "minecraft",
    "java",
    "fabricloader",
    "forge",
    "neoforge",
    "quilt_loader",
];

/// Splits a Fabric-style dependency map into the platform requirements and
/// the mod dependencies.
fn fabric_deps(
    v: &Value,
    key: &str,
    kind: DepKind,
    meta: &mut ModMetadata,
    out: &mut Vec<Dependency>,
) {
    let Some(Value::Object(map)) = v.get(key) else {
        return;
    };
    for (id, req) in map {
        let range = requirement(req);
        match id.as_str() {
            "minecraft" => meta.minecraft = meta.minecraft.clone().or(range),
            "java" => meta.java = meta.java.clone().or(range),
            "fabricloader" | "quilt_loader" => {
                meta.platform_version = meta.platform_version.clone().or(range)
            }
            _ => {
                let mut d = Dependency::new(id.clone(), kind);
                d.version_range = range;
                out.push(d);
            }
        }
    }
}

/// Reads a `fabric.mod.json` (also used for Quilt's `fabric_loader` block).
pub fn parse_fabric_json(text: &str, file: &str) -> Result<ModMetadata, MetadataError> {
    let v: Value = serde_json::from_str(text).map_err(|e| json_error(file, e))?;
    let mut meta = ModMetadata {
        loader: Loader::Fabric,
        id: opt_string(&v, "id").unwrap_or_default(),
        name: opt_string(&v, "name"),
        version: opt_string(&v, "version"),
        description: opt_string(&v, "description"),
        authors: authors_of(&v),
        license: license_of(&v),
        contact: contact_of(&v),
        icon: match v.get("icon") {
            Some(Value::String(s)) => Some(s.clone()),
            Some(o) => opt_string(o, "path"),
            None => None,
        },
        environment: v
            .get("environment")
            .and_then(Value::as_str)
            .map(Side::parse)
            .unwrap_or(Side::Unknown),
        minecraft: None,
        java: None,
        loader_version: None,
        platform_version: None,
        dependencies: Vec::new(),
        entrypoints: entrypoints_of(v.get("entrypoints")),
        mixins: mixin_list(v.get("mixins")),
        access_widener: opt_string(&v, "accessWidener"),
        access_transformer: None,
        nested_jars: nested_jars_of(v.get("jars")),
        provides: Vec::new(),
        additional_mods: Vec::new(),
        sources: vec![file.to_owned()],
        warnings: Vec::new(),
    };
    let mut deps = Vec::new();
    fabric_deps(&v, "depends", DepKind::Required, &mut meta, &mut deps);
    fabric_deps(&v, "recommends", DepKind::Optional, &mut meta, &mut deps);
    fabric_deps(&v, "suggests", DepKind::Suggested, &mut meta, &mut deps);
    fabric_deps(&v, "conflicts", DepKind::Incompatible, &mut meta, &mut deps);
    fabric_deps(&v, "breaks", DepKind::Discouraged, &mut meta, &mut deps);
    if let Some(Value::Object(map)) = v.get("provides") {
        meta.provides.extend(map.keys().cloned());
    }
    meta.dependencies = deps;
    if meta.id.is_empty() {
        meta.warnings
            .push(format!("{file} has no id; the mod id is unknown"));
    }
    if meta.version.as_deref().is_some_and(|v| v.contains("${")) {
        meta.warnings.push(format!(
            "{file} has an unresolved version placeholder {:?}",
            meta.version.as_deref().unwrap_or("")
        ));
    }
    Ok(meta)
}

/// Quilt's dependency list: ids, or objects with `id`, `versions`, `optional`.
fn quilt_depends(list: &Value, out: &mut Vec<Dependency>) {
    let Some(Value::Array(items)) = Some(list) else {
        return;
    };
    for item in items {
        let (id, range, optional) = match item {
            Value::String(s) => (s.clone(), None, false),
            Value::Object(_) => (
                opt_string(item, "id").unwrap_or_default(),
                item.get("versions").and_then(requirement),
                item.get("optional").and_then(Value::as_bool).unwrap_or(false),
            ),
            _ => continue,
        };
        if id.is_empty() {
            continue;
        }
        let mut d = Dependency::new(
            id,
            if optional {
                DepKind::Optional
            } else {
                DepKind::Required
            },
        );
        d.version_range = range;
        out.push(d);
    }
}

/// Reads a `quilt.mod.json`. The `fabric_loader` block, when present, is read
/// with the Fabric rules and merged, since a Quilt mod may ship both.
pub fn parse_quilt_json(text: &str, file: &str) -> Result<ModMetadata, MetadataError> {
    let v: Value = serde_json::from_str(text).map_err(|e| json_error(file, e))?;
    let ql = v.get("quilt_loader").cloned().unwrap_or(Value::Null);
    let md = ql.get("metadata").cloned().unwrap_or(Value::Null);
    let mut meta = ModMetadata {
        loader: Loader::Quilt,
        id: opt_string(&ql, "id").unwrap_or_default(),
        name: opt_string(&md, "name"),
        version: opt_string(&ql, "version"),
        description: opt_string(&md, "description"),
        authors: match md.get("contributors") {
            Some(Value::Object(map)) => map.keys().cloned().collect(),
            Some(Value::Array(list)) => list
                .iter()
                .filter_map(|c| {
                    c.as_str()
                        .map(str::to_owned)
                        .or_else(|| opt_string(c, "name"))
                })
                .collect(),
            _ => Vec::new(),
        },
        license: license_of(&md),
        contact: contact_of(&md),
        icon: opt_string(&md, "icon"),
        environment: Side::Unknown,
        minecraft: None,
        java: None,
        loader_version: None,
        platform_version: None,
        dependencies: Vec::new(),
        entrypoints: entrypoints_of(ql.get("entrypoints")),
        mixins: mixin_list(ql.get("mixin").or_else(|| v.get("mixin"))),
        access_widener: opt_string(&ql, "access_widener").or_else(|| opt_string(&v, "access_widener")),
        access_transformer: None,
        nested_jars: nested_jars_of(ql.get("jars")),
        provides: Vec::new(),
        additional_mods: Vec::new(),
        sources: vec![file.to_owned()],
        warnings: Vec::new(),
    };
    let mut deps = Vec::new();
    quilt_depends(ql.get("depends").unwrap_or(&Value::Null), &mut deps);
    if let Some(Value::Array(list)) = ql.get("provides") {
        for p in list {
            if let Some(id) = p.as_str().map(str::to_owned).or_else(|| opt_string(p, "id")) {
                meta.provides.push(id);
            }
        }
    }
    // The Fabric block of a Quilt mod carries what the Quilt block leaves out.
    if let Some(fl) = v.get("fabric_loader").filter(|f| f.is_object()) {
        let fabric_text = fl.to_string();
        if let Ok(f) = parse_fabric_json(&fabric_text, "quilt.mod.json#/fabric_loader") {
            if meta.id.is_empty() {
                meta.id = f.id;
            }
            if meta.name.is_none() {
                meta.name = f.name;
            }
            if meta.version.is_none() {
                meta.version = f.version;
            }
            if meta.description.is_none() {
                meta.description = f.description;
            }
            if meta.authors.is_empty() {
                meta.authors = f.authors;
            }
            if meta.license.is_none() {
                meta.license = f.license;
            }
            if meta.contact.is_empty() {
                meta.contact = f.contact;
            }
            if meta.icon.is_none() {
                meta.icon = f.icon;
            }
            meta.environment = meta.environment.merge(f.environment);
            meta.minecraft = meta.minecraft.or(f.minecraft);
            meta.java = meta.java.or(f.java);
            meta.loader_version = meta.loader_version.or(f.loader_version);
            // A Quilt mod's Fabric block is a second, real declaration: it
            // names the entry points and mixins used when the mod runs on
            // Fabric Loader. Both sets are kept.
            for ep in f.entrypoints {
                if !meta
                    .entrypoints
                    .iter()
                    .any(|e| e.name == ep.name && e.value == ep.value)
                {
                    meta.entrypoints.push(ep);
                }
            }
            for m in f.mixins {
                if !meta.mixins.iter().any(|x| x.config == m.config) {
                    meta.mixins.push(m);
                }
            }
            meta.access_widener = meta.access_widener.or(f.access_widener);
            meta.nested_jars.extend(f.nested_jars);
            meta.provides.extend(f.provides);
            for d in f.dependencies {
                if !deps.iter().any(|e| e.id == d.id) {
                    deps.push(d);
                }
            }
        }
    }
    for d in &mut deps {
        match d.id.as_str() {
            "minecraft" => meta.minecraft = meta.minecraft.clone().or(d.version_range.take()),
            "java" => meta.java = meta.java.clone().or(d.version_range.take()),
            "quilt_loader" | "fabricloader" => {
                meta.platform_version = meta.platform_version.clone().or(d.version_range.take())
            }
            _ => {}
        }
    }
    deps.retain(|d| !LOADER_IDS.contains(&d.id.as_str()));
    meta.dependencies = deps;
    if meta.id.is_empty() {
        meta.warnings
            .push(format!("{file} has no quilt_loader.id; the mod id is unknown"));
    }
    Ok(meta)
}

/// The main attributes of `META-INF/MANIFEST.MF`, with continuation lines joined.
pub fn parse_manifest(text: &str) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let mut key: Option<String> = None;
    let mut value = String::new();
    for line in text.replace("\r\n", "\n").replace('\r', "\n").lines() {
        if line.is_empty() {
            break; // end of the main section
        }
        if let Some(rest) = line.strip_prefix(' ') {
            value.push_str(rest);
            continue;
        }
        if let Some(k) = key.take() {
            out.insert(k, std::mem::take(&mut value));
        }
        if let Some((k, v)) = line.split_once(':') {
            key = Some(k.trim().to_owned());
            value = v.strip_prefix(' ').unwrap_or(v).to_owned();
        }
    }
    if let Some(k) = key {
        out.insert(k, value);
    }
    out
}

fn toml_string(table: &toml::Table, key: &str) -> Option<String> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Reads a `mods.toml` (Forge) or `neoforge.mods.toml` (NeoForge).
///
/// `manifest` supplies `Implementation-Version` for the `${file.jarVersion}`
/// placeholder. A file a TOML parser refuses is read line by line for its
/// identity, as a loader that reads past what it does not need would.
pub fn parse_mods_toml(
    text: &str,
    file: &str,
    loader: Loader,
    manifest: Option<&BTreeMap<String, String>>,
) -> Result<ModMetadata, MetadataError> {
    let doc: toml::Table = match toml::from_str(text) {
        Ok(doc) => doc,
        Err(e) => {
            let mut meta = mods_toml_lines(text, loader);
            meta.sources = vec![file.to_owned()];
            meta.warnings.push(format!(
                "{file} is not valid TOML ({e}); its identity was read line by line and its dependencies are unknown"
            ));
            return Ok(meta);
        }
    };
    let mods = doc.get("mods").and_then(toml::Value::as_array);
    let first = mods
        .and_then(|m| m.first())
        .and_then(toml::Value::as_table)
        .cloned()
        .unwrap_or_default();
    let mut meta = ModMetadata {
        loader,
        id: toml_string(&first, "modId").unwrap_or_default(),
        name: toml_string(&first, "displayName"),
        version: toml_string(&first, "version"),
        description: toml_string(&first, "description"),
        authors: toml_string(&first, "authors")
            .map(|a| a.split(',').map(|s| s.trim().to_owned()).collect())
            .unwrap_or_default(),
        license: toml_string(&doc, "license"),
        contact: BTreeMap::new(),
        icon: toml_string(&first, "logoFile"),
        environment: if doc.get("clientSideOnly").and_then(toml::Value::as_bool) == Some(true) {
            Side::Client
        } else {
            Side::Unknown
        },
        minecraft: None,
        java: None,
        loader_version: toml_string(&doc, "loaderVersion"),
        platform_version: None,
        dependencies: Vec::new(),
        entrypoints: Vec::new(),
        mixins: Vec::new(),
        access_widener: None,
        access_transformer: None,
        nested_jars: Vec::new(),
        provides: Vec::new(),
        additional_mods: Vec::new(),
        sources: vec![file.to_owned()],
        warnings: Vec::new(),
    };
    if let Some(url) = toml_string(&doc, "issueTrackerURL") {
        meta.contact.insert("issues".to_owned(), url);
    }
    if let Some(url) = toml_string(&first, "displayURL") {
        meta.contact.insert("homepage".to_owned(), url);
    }
    if let Some(url) = toml_string(&first, "updateJSONURL") {
        meta.contact.insert("update".to_owned(), url);
    }
    if let Some(list) = mods {
        for m in list.iter().skip(1).filter_map(toml::Value::as_table) {
            if let Some(id) = toml_string(m, "modId") {
                meta.additional_mods.push(ModEntry {
                    id,
                    name: toml_string(m, "displayName"),
                    version: toml_string(m, "version"),
                });
            }
        }
    }
    // `[[mixins]]` (Forge 1.15+): config and side.
    if let Some(list) = doc.get("mixins").and_then(toml::Value::as_array) {
        for m in list.iter().filter_map(toml::Value::as_table) {
            if let Some(config) = toml_string(m, "config") {
                meta.mixins.push(MixinConfig {
                    config,
                    environment: toml_string(m, "side"),
                });
            }
        }
    }
    // `[[dependencies.<mod id>]]`.
    if let Some(deps) = doc.get("dependencies").and_then(toml::Value::as_table) {
        for (owner, list) in deps {
            let Some(list) = list.as_array() else {
                continue;
            };
            for d in list.iter().filter_map(toml::Value::as_table) {
                let id = toml_string(d, "modId").unwrap_or_default();
                if id.is_empty() {
                    continue;
                }
                let kind = match d.get("type").and_then(toml::Value::as_str) {
                    Some(t) => match t.to_ascii_lowercase().as_str() {
                        "required" => DepKind::Required,
                        "optional" => DepKind::Optional,
                        "incompatible" => DepKind::Incompatible,
                        "discouraged" => DepKind::Discouraged,
                        _ => DepKind::Required,
                    },
                    // The older spelling.
                    None => {
                        if d.get("mandatory").and_then(toml::Value::as_bool) == Some(true) {
                            DepKind::Required
                        } else {
                            DepKind::Optional
                        }
                    }
                };
                let range = toml_string(d, "versionRange");
                let ordering = toml_string(d, "ordering");
                let mut dep = Dependency::new(id.clone(), kind);
                dep.side = toml_string(d, "side").map(|s| Side::parse(&s));
                dep.ordering = ordering.clone();
                dep.reason = toml_string(d, "reason");
                dep.version_range = range.clone();
                match id.as_str() {
                    "minecraft" => meta.minecraft = meta.minecraft.clone().or(range),
                    "java" => meta.java = meta.java.clone().or(range),
                    "forge" | "neoforge" | "fml" => {
                        meta.platform_version = meta.platform_version.clone().or(range)
                    }
                    _ => {
                        if ordering.as_deref().is_some_and(|o| o.eq_ignore_ascii_case("BEFORE")) {
                            dep.kind = DepKind::LoadBefore;
                        }
                        if owner == &meta.id || meta.id.is_empty() {
                            meta.dependencies.push(dep);
                        }
                    }
                }
            }
        }
    }
    // `${file.jarVersion}` is filled from the manifest at load time.
    if meta.version.as_deref() == Some("${file.jarVersion}") {
        match manifest.and_then(|m| m.get("Implementation-Version")) {
            Some(v) if !v.is_empty() => meta.version = Some(v.clone()),
            _ => meta.warnings.push(
                "version is ${file.jarVersion} and the manifest has no Implementation-Version"
                    .to_owned(),
            ),
        }
    }
    if meta.version.as_deref().is_some_and(|v| v.contains("${")) {
        meta.warnings.push(format!(
            "version {:?} has an unresolved placeholder",
            meta.version.as_deref().unwrap_or("")
        ));
    }
    if meta.id.is_empty() {
        meta.warnings
            .push(format!("{file} has no [[mods]] modId; the mod id is unknown"));
    }
    Ok(meta)
}

/// Identity from a `mods.toml` a TOML parser refuses: `key = "value"` lines of
/// the top level and the first `[[mods]]` table.
fn mods_toml_lines(text: &str, loader: Loader) -> ModMetadata {
    let mut meta = ModMetadata {
        loader,
        ..ModMetadata::default()
    };
    // 0: top level, 1: the first [[mods]], 2: past it.
    let mut section = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            let name = line.trim_matches(['[', ']']).trim();
            section = match (section, name) {
                (0, "mods") => 1,
                _ => 2,
            };
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let Some(value) = value
            .strip_prefix('"')
            .and_then(|v| v.split_once('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|v| v.split_once('\'')))
            .map(|(v, _)| v.to_owned())
        else {
            continue;
        };
        match (section, key.trim()) {
            (0, "license") => meta.license = Some(value),
            (1, "modId") if meta.id.is_empty() => meta.id = value,
            (1, "displayName") => meta.name = Some(value),
            (1, "version") => meta.version = Some(value),
            _ => {}
        }
    }
    meta
}

/// Legacy Forge `mcmod.info`: identity only.
pub fn parse_mcmod_info(text: &str, file: &str) -> Option<ModMetadata> {
    let value: Value = serde_json::from_str(text).ok()?;
    let first = match &value {
        Value::Array(mods) => mods.first(),
        Value::Object(root) => root
            .get("modList")
            .and_then(Value::as_array)
            .and_then(|mods| mods.first()),
        _ => None,
    }?
    .as_object()?;
    let get = |k: &str| {
        first
            .get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    Some(ModMetadata {
        loader: Loader::Forge,
        id: get("modid").unwrap_or_default(),
        name: get("name"),
        version: get("version"),
        description: get("description"),
        authors: get("authorList")
            .map(|a| a.split(',').map(|s| s.trim().to_owned()).collect())
            .unwrap_or_default(),
        sources: vec![file.to_owned()],
        warnings: vec![
            "mcmod.info is legacy Forge metadata: dependencies and licence are not declared there"
                .to_owned(),
        ],
        ..ModMetadata::default()
    })
}

const FABRIC_JSON: &str = "fabric.mod.json";
const QUILT_JSON: &str = "quilt.mod.json";
const NEOFORGE_TOML: &str = "META-INF/neoforge.mods.toml";
const FORGE_TOML: &str = "META-INF/mods.toml";
const MANIFEST: &str = "META-INF/MANIFEST.MF";
const MCMOD_INFO: &str = "mcmod.info";

/// Reads whichever metadata files the archive holds and identifies the loader.
///
/// A jar may hold several files: a Quilt mod often carries `fabric.mod.json`
/// too, and a jar built for one loader may carry the other loader's file as an
/// unfilled template. The loader is decided by the file that names a real mod,
/// never by the file name of the jar.
pub fn read(archive: &mut Archive) -> Result<ModMetadata, MetadataError> {
    let manifest = archive
        .read_text_opt(MANIFEST)
        .ok()
        .flatten()
        .map(|t| parse_manifest(&t))
        .unwrap_or_default();
    let mut meta: Option<ModMetadata> = None;
    let mut errors: Vec<String> = Vec::new();

    if let Some(text) = archive.read_text_opt(QUILT_JSON).ok().flatten() {
        match parse_quilt_json(&text, QUILT_JSON) {
            Ok(m) => meta = Some(m),
            Err(e) => errors.push(e.to_string()),
        }
    }
    if meta.is_none() {
        if let Some(text) = archive.read_text_opt(FABRIC_JSON).ok().flatten() {
            match parse_fabric_json(&text, FABRIC_JSON) {
                Ok(m) => meta = Some(m),
                Err(e) => errors.push(e.to_string()),
            }
        }
    }
    if meta.is_none() {
        for (file, loader) in [(NEOFORGE_TOML, Loader::NeoForge), (FORGE_TOML, Loader::Forge)] {
            let Some(text) = archive.read_text_opt(file).ok().flatten() else {
                continue;
            };
            match parse_mods_toml(&text, file, loader, Some(&manifest)) {
                Ok(m) if !m.id.is_empty() && !m.id.contains("${") => {
                    meta = Some(m);
                    break;
                }
                Ok(m) => {
                    // An unfilled template: keep it only as a last resort.
                    if meta.is_none() {
                        meta = Some(m);
                    }
                }
                Err(e) => errors.push(e.to_string()),
            }
        }
    }
    if meta.is_none() {
        if let Some(text) = archive.read_text_opt(MCMOD_INFO).ok().flatten() {
            meta = parse_mcmod_info(&text, MCMOD_INFO);
        }
    }
    let mut meta = match meta {
        Some(m) => m,
        None => {
            let mut m = ModMetadata {
                loader: if manifest.contains_key("FMLCorePlugin") {
                    Loader::Forge
                } else {
                    Loader::Unknown
                },
                ..ModMetadata::default()
            };
            m.warnings.push(
                "no mod metadata file found (fabric.mod.json, quilt.mod.json, META-INF/neoforge.mods.toml, META-INF/mods.toml, mcmod.info)".to_owned(),
            );
            m.warnings.extend(errors);
            return Ok(m);
        }
    };
    meta.warnings.extend(errors);

    // The manifest adds what the metadata files leave out.
    if !meta.sources.iter().any(|s| s == MANIFEST) && !manifest.is_empty() {
        meta.sources.push(MANIFEST.to_owned());
    }
    if let Some(configs) = manifest.get("MixinConfigs") {
        for config in configs.split(',').map(str::trim).filter(|c| !c.is_empty()) {
            if !meta.mixins.iter().any(|m| m.config == config) {
                meta.mixins.push(MixinConfig {
                    config: config.to_owned(),
                    environment: None,
                });
            }
        }
    }
    if meta.access_transformer.is_none() {
        if let Some(at) = manifest.get("FMLAT").filter(|a| !a.is_empty()) {
            meta.access_transformer = Some(at.clone());
        } else if archive.has("META-INF/accesstransformer.cfg") {
            meta.access_transformer = Some("META-INF/accesstransformer.cfg".to_owned());
        }
    }
    if meta.loader == Loader::Unknown && manifest.contains_key("FMLCorePlugin") {
        meta.loader = Loader::Forge;
    }
    // Nested jars on disk that the metadata did not list.
    let names = archive.file_names();
    for name in names {
        if let Some(rest) = name.strip_prefix("META-INF/jars/") {
            if !rest.contains('/') && !meta.nested_jars.contains(&name) {
                meta.nested_jars.push(name.clone());
            }
        }
    }
    meta.nested_jars.sort();
    Ok(meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fabric_metadata() {
        let text = r#"{
          "schemaVersion": 1,
          "id": "example-mod",
          "version": "1.0.0",
          "name": "Example Mod",
          "description": "An example",
          "authors": ["Alice", {"name": "Bob"}],
          "contact": {"homepage": "https://example.com", "issues": "https://example.com/issues"},
          "license": ["MIT", "Apache-2.0"],
          "environment": "*",
          "entrypoints": {
            "main": ["com.example.ExampleMod"],
            "client": ["com.example.ExampleClient", {"adapter": "kotlin", "value": "com.example.Kt"}]
          },
          "mixins": ["example-mod.mixins.json", {"config": "example-mod.client.mixins.json", "environment": "client"}],
          "depends": {"fabricloader": ">=0.19.0", "minecraft": "26.3", "java": ">=25", "fabric-api": "*", "other": ">=1.2"},
          "recommends": {"rec": "*"},
          "suggests": {"sug": "*"},
          "conflicts": {"conf": "<2"},
          "breaks": {"brk": "*"},
          "accessWidener": "example-mod.classtweaker",
          "jars": [{"file": "META-INF/jars/inner.jar"}]
        }"#;
        let m = parse_fabric_json(text, FABRIC_JSON).unwrap();
        assert_eq!(m.loader, Loader::Fabric);
        assert_eq!(m.id, "example-mod");
        assert_eq!(m.version.as_deref(), Some("1.0.0"));
        assert_eq!(m.authors, vec!["Alice", "Bob"]);
        assert_eq!(m.license.as_deref(), Some("MIT OR Apache-2.0"));
        assert_eq!(m.environment, Side::Both);
        assert_eq!(m.minecraft.as_deref(), Some("26.3"));
        assert_eq!(m.java.as_deref(), Some(">=25"));
        assert_eq!(m.platform_version.as_deref(), Some(">=0.19.0"));
        assert_eq!(m.access_widener.as_deref(), Some("example-mod.classtweaker"));
        assert_eq!(m.nested_jars, vec!["META-INF/jars/inner.jar"]);
        assert_eq!(m.mixins.len(), 2);
        assert_eq!(m.mixins[1].environment.as_deref(), Some("client"));
        let dep = |id: &str| m.dependencies.iter().find(|d| d.id == id).unwrap();
        assert_eq!(dep("fabric-api").kind, DepKind::Required);
        assert_eq!(dep("other").version_range.as_deref(), Some(">=1.2"));
        assert_eq!(dep("rec").kind, DepKind::Optional);
        assert_eq!(dep("sug").kind, DepKind::Suggested);
        assert_eq!(dep("conf").kind, DepKind::Incompatible);
        assert_eq!(dep("brk").kind, DepKind::Discouraged);
        assert!(m.dependencies.iter().all(|d| !LOADER_IDS.contains(&d.id.as_str())));
        let ep = |name: &str| m.entrypoints.iter().find(|e| e.name == name).unwrap();
        assert_eq!(ep("main").value, "com.example.ExampleMod");
        assert_eq!(ep("main").side, Side::Both);
        assert_eq!(ep("client").side, Side::Client);
        assert_eq!(
            m.entrypoints
                .iter()
                .find(|e| e.value == "com.example.Kt")
                .unwrap()
                .adapter
                .as_deref(),
            Some("kotlin")
        );
    }

    #[test]
    fn quilt_metadata_with_fabric_block() {
        let text = r#"{
          "schema_version": 1,
          "quilt_loader": {
            "group": "org.example",
            "id": "quilted",
            "version": "2.0.0",
            "metadata": {
              "name": "Quilted",
              "description": "A Quilt mod",
              "contributors": {"Alice": "Owner"},
              "contact": {"homepage": "https://example.com"},
              "license": "Apache-2.0"
            },
            "depends": ["mixinextras", {"id": "lib", "versions": ">=1.0.0"}, {"id": "opt", "optional": true}],
            "provides": [{"id": "fabric-api"}],
            "entrypoints": {"init": ["com.example.Quilted"]},
            "mixin": ["quilted.mixins.json"],
            "access_widener": "quilted.classtweaker"
          },
          "fabric_loader": {
            "id": "quilted",
            "version": "2.0.0",
            "environment": "client",
            "entrypoints": {"main": ["com.example.Quilted"]},
            "depends": {"minecraft": "26.3", "quilt_loader": "*"}
          }
        }"#;
        let m = parse_quilt_json(text, QUILT_JSON).unwrap();
        assert_eq!(m.loader, Loader::Quilt);
        assert_eq!(m.id, "quilted");
        assert_eq!(m.name.as_deref(), Some("Quilted"));
        assert_eq!(m.authors, vec!["Alice"]);
        assert_eq!(m.license.as_deref(), Some("Apache-2.0"));
        assert_eq!(m.environment, Side::Client);
        assert_eq!(m.minecraft.as_deref(), Some("26.3"));
        assert_eq!(m.access_widener.as_deref(), Some("quilted.classtweaker"));
        assert_eq!(m.mixins.len(), 1);
        assert_eq!(m.provides, vec!["fabric-api"]);
        let dep = |id: &str| m.dependencies.iter().find(|d| d.id == id).unwrap();
        assert_eq!(dep("lib").kind, DepKind::Required);
        assert_eq!(dep("lib").version_range.as_deref(), Some(">=1.0.0"));
        assert_eq!(dep("opt").kind, DepKind::Optional);
        assert!(m.dependencies.iter().all(|d| d.id != "minecraft"));
    }

    #[test]
    fn neoforge_metadata() {
        let text = r#"
modLoader = "javafml"
loaderVersion = "[4,)"
license = "MIT"
issueTrackerURL = "https://example.com/issues"

[[mods]]
modId = "ruby"
version = "${file.jarVersion}"
displayName = "Ruby"
description = "Rubies"
authors = "Alice, Bob"
displayURL = "https://example.com"
logoFile = "logo.png"

[[dependencies.ruby]]
modId = "neoforge"
type = "required"
versionRange = "[26.1,)"
ordering = "NONE"
side = "BOTH"

[[dependencies.ruby]]
modId = "minecraft"
type = "required"
versionRange = "[26.1,26.2)"

[[dependencies.ruby]]
modId = "jei"
type = "optional"
versionRange = "*"
side = "CLIENT"

[[dependencies.ruby]]
modId = "oldlib"
type = "incompatible"
versionRange = "<2"

[[dependencies.ruby]]
modId = "geckolib"
type = "discouraged"
reason = "Use the built-in animation instead"

[[dependencies.ruby]]
modId = "firstmod"
type = "required"
ordering = "BEFORE"

[[mixins]]
config = "ruby.mixins.json"
side = "BOTH"
"#;
        let manifest: BTreeMap<String, String> = [(
            "Implementation-Version".to_owned(),
            "1.4.2".to_owned(),
        )]
        .into_iter()
        .collect();
        let m = parse_mods_toml(text, NEOFORGE_TOML, Loader::NeoForge, Some(&manifest)).unwrap();
        assert_eq!(m.loader, Loader::NeoForge);
        assert_eq!(m.id, "ruby");
        assert_eq!(m.version.as_deref(), Some("1.4.2"));
        assert_eq!(m.authors, vec!["Alice", "Bob"]);
        assert_eq!(m.license.as_deref(), Some("MIT"));
        assert_eq!(m.minecraft.as_deref(), Some("[26.1,26.2)"));
        assert_eq!(m.loader_version.as_deref(), Some("[4,)"));
        assert_eq!(m.platform_version.as_deref(), Some("[26.1,)"));
        assert_eq!(m.mixins[0].config, "ruby.mixins.json");
        let dep = |id: &str| m.dependencies.iter().find(|d| d.id == id).unwrap();
        assert_eq!(dep("jei").kind, DepKind::Optional);
        assert_eq!(dep("jei").side, Some(Side::Client));
        assert_eq!(dep("oldlib").kind, DepKind::Incompatible);
        assert_eq!(dep("geckolib").kind, DepKind::Discouraged);
        assert_eq!(dep("firstmod").kind, DepKind::LoadBefore);
        assert!(m.dependencies.iter().all(|d| !LOADER_IDS.contains(&d.id.as_str())));
    }

    #[test]
    fn forge_legacy_mandatory_field() {
        let text = r#"
modLoader="javafml"
loaderVersion="[52,)"
license="All Rights Reserved"
[[mods]]
modId="examplemod"
version="1.0.0.0"
displayName="Example Mod"
[[dependencies.examplemod]]
modId="forge"
mandatory=true
versionRange="[52,)"
[[dependencies.examplemod]]
modId="minecraft"
mandatory=true
versionRange="[1.21.1,)"
[[dependencies.examplemod]]
modId="soft"
mandatory=false
versionRange="*"
"#;
        let m = parse_mods_toml(text, FORGE_TOML, Loader::Forge, None).unwrap();
        assert_eq!(m.loader, Loader::Forge);
        assert_eq!(m.id, "examplemod");
        assert_eq!(m.license.as_deref(), Some("All Rights Reserved"));
        assert_eq!(m.minecraft.as_deref(), Some("[1.21.1,)"));
        assert_eq!(m.dependencies.len(), 1);
        assert_eq!(m.dependencies[0].id, "soft");
        assert_eq!(m.dependencies[0].kind, DepKind::Optional);
    }

    #[test]
    fn mods_toml_broken_falls_back_to_lines() {
        let text = "modLoader=\"javafml\"\nlicense=\"MIT\"\n[[mods]]\nmodId=\"broken\"\nversion=\"1.0\"\nthis is not toml = = =\n";
        let m = parse_mods_toml(text, FORGE_TOML, Loader::Forge, None).unwrap();
        assert_eq!(m.id, "broken");
        assert_eq!(m.version.as_deref(), Some("1.0"));
        assert_eq!(m.license.as_deref(), Some("MIT"));
        assert!(m.warnings.iter().any(|w| w.contains("not valid TOML")));
    }

    #[test]
    fn manifest_continuations() {
        let text = "Manifest-Version: 1.0\r\nImplementation-Version: 1.2.3\r\nMixinConfigs: a.mixins.\r\n json,b.mixins.json\r\nFMLAT: at.cfg\r\n\r\nName: x\r\n";
        let m = parse_manifest(text);
        assert_eq!(m["Implementation-Version"], "1.2.3");
        assert_eq!(m["MixinConfigs"], "a.mixins.json,b.mixins.json");
        assert_eq!(m["FMLAT"], "at.cfg");
        assert!(!m.contains_key("Name"));
    }

    #[test]
    fn legacy_mcmod_info() {
        let m = parse_mcmod_info(
            r#"[{"modid":"legacy","name":"Legacy","version":"1.0","authorList":"A,B"}]"#,
            MCMOD_INFO,
        )
        .unwrap();
        assert_eq!(m.loader, Loader::Forge);
        assert_eq!(m.id, "legacy");
        assert_eq!(m.authors, vec!["A", "B"]);
    }
}
