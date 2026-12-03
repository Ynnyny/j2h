//! Module C: turns what intake and the analyzer found into `JavaHorizonIR`
//! features, by rule.
//!
//! Every feature is one thing that can be converted and tested on its own: a
//! block, a recipe, an overridden `Block.use`, an event handler, a mixin
//! injector. The rules record where each feature came from and why it was
//! classified the way it was. Nothing here decides that a feature is
//! converted or verified; those fields stay `pending` and `not_run` until
//! the stages that do that work set them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::Value;

use crate::analysis::{Analysis, ClassFacts, Confidence, GameKind, MethodFacts};
use crate::archive::Limits;
use crate::intake::{LoadedMod, ResourceEntry, ResourceKind, ResourceRoot};
use crate::ir::{
    Category, ConversionStatus, Feature, FeatureKind, Generator, Io, IrDependency, IrUncertainty,
    JavaHorizonIr, RequiredCapability, Route, SourceLocation, SourceMod, TestStatus, IR_VERSION,
};
use crate::metadata::Side;

/// How far a feature's dependencies are followed through the call graph.
const MAX_CALL_DEPTH: usize = 16;

/// Dependency ids that are the platform rather than another mod.
const PLATFORM_IDS: [&str; 6] = [
    "minecraft",
    "java",
    "fabricloader",
    "quilt_loader",
    "forge",
    "neoforge",
];

/// Dependency ids that are API libraries the mod builds on.
const LIBRARY_IDS: [&str; 4] = ["fabric-api", "fabric", "qsl", "quilted_fabric_api"];

/// Builds the IR of a loaded mod.
pub fn build(
    loaded: &LoadedMod,
    analysis: &Analysis,
    generator: Generator,
    limits: Limits,
) -> JavaHorizonIr {
    let mut b = Builder {
        loaded,
        analysis,
        limits,
        features: BTreeMap::new(),
        class_features: BTreeMap::new(),
        deferred_modid: BTreeMap::new(),
        pending_notes: Vec::new(),
    };
    b.content_from_resources();
    b.registrations();
    b.game_classes();
    b.behaviours();
    b.event_handlers();
    b.mixins();
    b.api_uses();
    b.entry_points();
    b.link_members();
    b.link_references();
    b.finish(generator)
}

struct Builder<'a> {
    loaded: &'a LoadedMod,
    analysis: &'a Analysis,
    limits: Limits,
    features: BTreeMap<String, Feature>,
    /// Implementation class -> the ids of the features it implements.
    class_features: BTreeMap<String, Vec<String>>,
    /// Class -> the mod id its `DeferredRegister` was created with.
    deferred_modid: BTreeMap<String, String>,
    /// Notes found while building, added to the IR's uncertainties.
    pending_notes: Vec<crate::analysis::Uncertainty>,
}

fn simple_name(internal: &str) -> &str {
    internal.rsplit('/').next().unwrap_or(internal)
}

/// The dotted name of an internal class name, inner classes included:
/// `a/B$C` gives `B.C`.
fn dotted_name(internal: &str) -> String {
    internal.replace('/', ".").replace('$', ".")
}

fn location_of(entry: &ResourceEntry) -> SourceLocation {
    SourceLocation {
        file: entry.path.clone(),
        class: None,
        member: None,
        line: None,
    }
}

impl Builder<'_> {
    fn class(&self, name: &str) -> Option<&ClassFacts> {
        self.analysis
            .index
            .get(name)
            .map(|i| &self.analysis.classes[*i])
    }

    fn method(&self, class: &str, member: &str) -> Option<&MethodFacts> {
        self.class(class)?
            .methods
            .iter()
            .find(|m| m.id() == member)
    }

    /// Adds a feature, or returns the one already there.
    fn feature(&mut self, kind: FeatureKind, category: Category, name: &str) -> String {
        let id = format!("{}:{name}", kind.as_str());
        if !self.features.contains_key(&id) {
            let mut feature = Feature::new(kind, category, name);
            feature.side = self.content_side();
            self.features.insert(id.clone(), feature);
        }
        id
    }

    fn content_side(&self) -> Side {
        match self.loaded.metadata.environment {
            Side::Unknown => Side::Both,
            side => side,
        }
    }

    fn get(&mut self, id: &str) -> &mut Feature {
        self.features
            .get_mut(id)
            .unwrap_or_else(|| panic!("feature {id} was not created"))
    }

    fn link_class(&mut self, class: &str, id: &str) {
        let ids = self.class_features.entry(class.to_owned()).or_default();
        if !ids.iter().any(|x| x == id) {
            ids.push(id.to_owned());
        }
    }

    // ------------------------------------------------------------ resources

    fn content_from_resources(&mut self) {
        let entries: Vec<ResourceEntry> = self.loaded.resources.clone();
        for entry in &entries {
            let Some(ns) = entry.namespace.as_deref() else {
                continue;
            };
            let rel = entry.relative.as_deref().unwrap_or("");
            let stem = rel.strip_suffix(".json").unwrap_or(rel);
            match entry.kind {
                ResourceKind::Blockstate => {
                    let id = self.feature(FeatureKind::Block, Category::Content, &format!("{ns}:{}", entry.name()));
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.note(format!("blockstate {}", entry.path));
                }
                ResourceKind::ItemDefinition | ResourceKind::ItemModel => {
                    let id = self.feature(FeatureKind::Item, Category::Content, &format!("{ns}:{}", entry.name()));
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.note(format!(
                        "{} {}",
                        if entry.kind == ResourceKind::ItemDefinition {
                            "item definition"
                        } else {
                            "item model (pre-1.21.4 layout)"
                        },
                        entry.path
                    ));
                }
                ResourceKind::Recipe => {
                    let name = strip_first(stem);
                    let id = self.feature(FeatureKind::Recipe, Category::Content, &format!("{ns}:{name}"));
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.note(format!("recipe {}", entry.path));
                }
                ResourceKind::LootTable => {
                    let name = strip_first(stem);
                    let id = self.feature(FeatureKind::LootTable, Category::Content, &format!("{ns}:{name}"));
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.note(format!("loot table {}", entry.path));
                }
                ResourceKind::Tag => {
                    let name = strip_first(stem);
                    let id = self.feature(FeatureKind::Tag, Category::Content, &format!("{ns}:{name}"));
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.note(format!("tag {}", entry.path));
                }
                ResourceKind::Worldgen => {
                    let name = strip_first(stem);
                    let id = self.feature(FeatureKind::Worldgen, Category::Content, &format!("{ns}:{name}"));
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.note(format!("worldgen data {}", entry.path));
                }
                ResourceKind::Advancement => {
                    let name = strip_first(stem);
                    let id = self.feature(FeatureKind::Advancement, Category::Content, &format!("{ns}:{name}"));
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.note(format!("advancement {}", entry.path));
                }
                ResourceKind::Structure => {
                    let name = strip_extension(strip_first(stem));
                    let id = self.feature(FeatureKind::Structure, Category::Content, &format!("{ns}:{name}"));
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.note(format!("structure {}", entry.path));
                }
                ResourceKind::BiomeModifier => {
                    let name = strip_first(strip_first(stem));
                    let id = self.feature(FeatureKind::Worldgen, Category::Content, &format!("{ns}:{name}"));
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.note(format!("biome modifier {}", entry.path));
                }
                ResourceKind::Dimension | ResourceKind::DimensionType => {
                    let name = strip_first(stem);
                    let id = self.feature(FeatureKind::Worldgen, Category::Content, &format!("{ns}:{name}"));
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.note(format!("{} {}", entry.kind.as_str(), entry.path));
                }
                ResourceKind::DamageType
                | ResourceKind::Predicate
                | ResourceKind::ItemModifier
                | ResourceKind::Function
                | ResourceKind::LootModifier
                | ResourceKind::OtherData => {
                    let id = self.feature(FeatureKind::Other, Category::Content, &format!("{ns}:{stem}"));
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.note(format!("{} {}", entry.kind.as_str(), entry.path));
                }
                // Assets that are not part of a block or an item are grouped
                // per namespace and kind: each group needs a Horizon
                // equivalent as a whole.
                ResourceKind::Shader
                | ResourceKind::Font
                | ResourceKind::Particle
                | ResourceKind::Sounds
                | ResourceKind::Sound
                | ResourceKind::OtherAsset => {
                    let category = if matches!(
                        entry.kind,
                        ResourceKind::Shader | ResourceKind::Font | ResourceKind::Particle
                    ) {
                        Category::Client
                    } else {
                        Category::Content
                    };
                    let name = format!("{ns}/{}", entry.kind.as_str());
                    let id = self.feature(FeatureKind::Other, category, &name);
                    let f = self.get(&id);
                    f.touch(location_of(entry));
                    f.description = format!("{} assets of {ns}", entry.kind.as_str());
                    f.note(format!("{} {}", entry.kind.as_str(), entry.path));
                }
                _ => {}
            }
        }
    }

    // -------------------------------------------------------- registrations

    fn registrations(&mut self) {
        let registrations = self.analysis.registrations.clone();
        // The registrations that name an id go first, so that a class which
        // is also instantiated with `new` is already linked to its id.
        let ordered = registrations.iter().filter(|r| {
            r.kind != crate::analysis::RegistrationKind::GameObject
        });
        let game_objects = registrations.iter().filter(|r| {
            r.kind == crate::analysis::RegistrationKind::GameObject
        });
        for r in ordered.chain(game_objects) {
            if r.kind == crate::analysis::RegistrationKind::DeferredRegister {
                if let Some(id) = &r.id {
                    self.deferred_modid.insert(r.class.clone(), id.clone());
                }
                continue;
            }
            let value = r.value_class.as_deref();
            let is_own_class = value.is_some_and(|v| self.class(v).is_some());
            if r.kind == crate::analysis::RegistrationKind::GameObject {
                let Some(class) = value else { continue };
                if !is_own_class {
                    continue;
                }
                // A block or item class that is also registered under an id
                // is already a feature; this one only names the class.
                if matches!(
                    r.registry.as_deref(),
                    Some("block_behaviour") | Some("item_behaviour")
                ) && self.class_features.get(class).is_some_and(|ids| !ids.is_empty())
                {
                    continue;
                }
                let Some(kind) = game_kind_to_feature(r.registry.as_deref()) else {
                    continue;
                };
                let category = if kind == FeatureKind::Renderer || kind == FeatureKind::Screen {
                    Category::Client
                } else {
                    Category::Content
                };
                let id = self.feature(kind, category, class);
                let side = self.class(class).map_or(Side::Unknown, |c| c.side);
                let f = self.get(&id);
                f.side = side;
                f.touch(SourceLocation {
                    file: "bytecode".to_owned(),
                    class: Some(r.class.clone()),
                    member: Some(r.method.clone()),
                    line: r.line,
                });
                f.note(r.evidence.clone());
                f.note("no registry id was resolved for this object");
                f.confidence = Confidence::Medium;
                self.link_class(class, &id);
                continue;
            }
            // A registration under an id.
            let Some(raw) = r.id.as_deref() else { continue };
            let full = if raw.contains(':') {
                raw.to_owned()
            } else {
                let ns = self
                    .deferred_modid
                    .get(&r.class)
                    .cloned()
                    .unwrap_or_else(|| self.loaded.metadata.id.clone());
                format!("{ns}:{raw}")
            };
            let Some(kind) = registry_to_feature(r.registry.as_deref()) else {
                continue;
            };
            let id = self.feature(kind, Category::Content, &full);
            let f = self.get(&id);
            f.touch(SourceLocation {
                file: "bytecode".to_owned(),
                class: Some(r.class.clone()),
                member: Some(r.method.clone()),
                line: r.line,
            });
            f.note(r.evidence.clone());
            if let Some(class) = value {
                if is_own_class {
                    f.note(format!("implemented by {class}"));
                    self.link_class(class, &id);
                }
            }
        }
    }

    /// Game classes the mod defines that no registration named: a block
    /// entity the game creates, a renderer, a payload type.
    fn game_classes(&mut self) {
        let classes: Vec<ClassFacts> = self.analysis.classes.clone();
        for class in &classes {
            let kind = match class.game_kind {
                Some(GameKind::BlockEntity) => FeatureKind::BlockEntity,
                Some(GameKind::Entity) => FeatureKind::Entity,
                Some(GameKind::Menu) => FeatureKind::Menu,
                Some(GameKind::Screen) => FeatureKind::Screen,
                Some(GameKind::Renderer) => FeatureKind::Renderer,
                Some(GameKind::BlockBehaviour) => FeatureKind::Block,
                Some(GameKind::ItemBehaviour) => FeatureKind::Item,
                _ => {
                    // An implemented game interface, by what it is.
                    match class
                        .game_interfaces
                        .iter()
                        .filter_map(|i| crate::analysis::game_kind(i))
                        .next()
                    {
                        Some(GameKind::Renderer) => FeatureKind::Renderer,
                        Some(GameKind::Screen) => FeatureKind::Screen,
                        Some(GameKind::Menu) => FeatureKind::Menu,
                        Some(GameKind::Network) => FeatureKind::Network,
                        _ => continue,
                    }
                }
            };
            let id = format!("{}:{}", kind.as_str(), class.name);
            // Already a feature, under its registry id or by its class.
            if self.features.contains_key(&id)
                || self
                    .class_features
                    .get(&class.name)
                    .is_some_and(|ids| !ids.is_empty())
            {
                continue;
            }
            let category = match kind {
                FeatureKind::Renderer | FeatureKind::Screen => Category::Client,
                FeatureKind::Network => Category::Communication,
                _ => Category::Content,
            };
            self.feature(kind, category, &class.name);
            let side = class.side;
            let base = class
                .external_super
                .clone()
                .or_else(|| class.game_interfaces.first().cloned())
                .unwrap_or_default();
            let f = self.get(&id);
            f.side = side;
            f.touch(SourceLocation {
                file: "bytecode".to_owned(),
                class: Some(class.name.clone()),
                member: None,
                line: None,
            });
            if !matches!(kind, FeatureKind::Block | FeatureKind::Item) {
                f.proposed_route = Route::Hooks;
            }
            f.description = format!("{} extends or implements {base}", class.name);
            f.note(format!(
                "{} is a {} the mod defines; its registry id is not in the bytecode",
                class.name,
                kind.as_str()
            ));
            f.confidence = Confidence::Medium;
            self.link_class(&class.name, &id);
        }
    }

    // ----------------------------------------------------------- behaviours

    fn behaviours(&mut self) {
        let classes: Vec<ClassFacts> = self.analysis.classes.clone();
        for class in &classes {
            if class.overrides.is_empty() {
                continue;
            }
            let base = class
                .game_kind
                .or_else(|| {
                    class
                        .game_interfaces
                        .first()
                        .and_then(|i| crate::analysis::game_kind(i))
                })
                .unwrap_or(GameKind::Other);
            for over in &class.overrides {
                let member = format!("{}{}", over.name, over.descriptor);
                let Some(method) = class.methods.iter().find(|m| m.id() == member) else {
                    continue;
                };
                let category = if class.side == Side::Client
                    || base == GameKind::Renderer
                    || base == GameKind::Screen
                {
                    Category::Client
                } else if base == GameKind::Network {
                    Category::Communication
                } else if over.name.starts_with("tick") {
                    Category::GameLogic
                } else {
                    Category::Gameplay
                };
                let name = format!("{}/{}", class.name, over.name);
                let id = self.feature(FeatureKind::Behaviour, category, &name);
                let owned = self.class_features.get(&class.name).cloned().unwrap_or_default();
                let mut feature = self.get(&id).clone();
                feature.side = class.side;
                feature.proposed_route = Route::Hooks;
                feature.confidence = over.confidence;
                feature.description = format!(
                    "{} replaces {} of {}",
                    class.name,
                    over.name,
                    over.inherited_from
                        .clone()
                        .unwrap_or_else(|| class.external_super.clone().unwrap_or_default())
                );
                feature.inputs = inputs_of(&method);
                feature.outputs = outputs_of(&method);
                feature.state_mutations = state_mutations_of(&method);
                feature.side_effects = side_effects_of(&method, &self.analysis.index);
                feature.touch(SourceLocation {
                    file: "bytecode".to_owned(),
                    class: Some(class.name.clone()),
                    member: Some(member.clone()),
                    line: method.line,
                });
                match &over.inherited_from {
                    Some(from) => feature.note(format!(
                        "{}.{member} has the signature of {from}.{}",
                        class.name, over.name
                    )),
                    None => feature.note(format!(
                        "{}.{member} could replace an inherited method; the game class was not available to confirm it",
                        class.name
                    )),
                }
                let replaced = over
                    .inherited_from
                    .clone()
                    .or_else(|| class.external_super.clone())
                    .unwrap_or_default();
                let hints = crate::loader_events::hints_for_method(&replaced, &over.name);
                if hints.is_empty() {
                    feature.note(format!(
                        "the Horizon hook catalog declares no hook for {replaced}.{}",
                        over.name
                    ));
                } else {
                    let names: Vec<&str> = hints.iter().map(|h| h.hook.as_str()).collect();
                    feature.note(format!(
                        "Horizon hooks for {replaced}.{}: {names:?} (official catalog)",
                        over.name
                    ));
                }
                feature.required_capabilities.push(RequiredCapability {
                    capability: format!("{}.{}", base.as_str(), over.name),
                    need: format!("replace {} of a {}", over.name, base.as_str()),
                    java_api: format!("{replaced}.{}", over.name),
                    hook_hints: hints,
                });
                for owner in owned {
                    feature.depends_on(owner);
                }
                self.features.insert(id.clone(), feature);
                self.link_class(&class.name, &id);
            }
        }
    }

    // -------------------------------------------------------- event handlers

    fn event_handlers(&mut self) {
        let events = self.analysis.events.clone();
        for event in &events {
            let (listener_class, listener_member) = match &event.listener {
                Some(l) => split_member(l).unwrap_or((event.class.clone(), event.method.clone())),
                None => (event.class.clone(), format!("{}{}", event.method, event.descriptor)),
            };
            let Some(method) = self.method(&listener_class, &listener_member).cloned() else {
                continue;
            };
            let category = event_category(&event.event);
            let name = format!(
                "{}/{}.{}",
                event.event,
                listener_class,
                method.name
            );
            let id = self.feature(FeatureKind::EventHandler, category, &name);
            let side = self.class(&listener_class).map_or(Side::Unknown, |c| c.side);
            let mut feature = self.get(&id).clone();
            feature.side = side;
            feature.proposed_route = Route::Hooks;
            feature.confidence = event.confidence;
            feature.description = format!("handles {}", dotted_name(&event.event));
            feature.events.push(event.event.clone());
            feature.inputs = inputs_of(&method);
            feature.outputs = outputs_of(&method);
            feature.state_mutations = state_mutations_of(&method);
            feature.side_effects = side_effects_of(&method, &self.analysis.index);
            feature.touch(SourceLocation {
                file: "bytecode".to_owned(),
                class: Some(listener_class.clone()),
                member: Some(listener_member.clone()),
                line: method.line,
            });
            if listener_class != event.class || listener_member != format!("{}{}", event.method, event.descriptor) {
                feature.touch(SourceLocation {
                    file: "bytecode".to_owned(),
                    class: Some(event.class.clone()),
                    member: Some(format!("{}{}", event.method, event.descriptor)),
                    line: event.line,
                });
            }
            feature.note(event.evidence.clone());
            if event.mutates_outcome {
                feature.note("cancels the event or replaces its result");
            }
            let simple = simple_name(&event.event).replace('$', ".");
            let hints = crate::loader_events::hints_for_event(&event.event);
            let official: Vec<&crate::ir::HookHint> = hints
                .iter()
                .filter(|h| h.origin == crate::ir::HookHintOrigin::OfficialCatalog)
                .collect();
            if official.is_empty() {
                let family: Vec<&str> = crate::hooks::for_event_family(&simple)
                    .iter()
                    .map(|h| h.name)
                    .collect();
                if family.is_empty() {
                    feature.note(format!(
                        "the Horizon hook catalog declares no hook for {simple}"
                    ));
                } else {
                    feature.note(format!(
                        "the Horizon hook catalog declares no hook for {simple} itself; its inner events map to {family:?}"
                    ));
                }
            } else {
                let detail: Vec<String> = official
                    .iter()
                    .map(|h| match crate::hooks::HOOKS.iter().find(|x| x.name == h.hook) {
                        Some(x) => format!("{} ({}, {})", x.name, x.side, x.contract),
                        None => h.hook.clone(),
                    })
                    .collect();
                feature.note(format!("Horizon hooks for {simple}: {}", detail.join(", ")));
            }
            for line in crate::loader_events::explain(&event.event) {
                feature.note(line);
            }
            if hints.is_empty() && crate::loader_events::parse(&event.event).is_some() {
                feature.note(format!("no hand-written mapping exists for {simple} either"));
            }
            feature.required_capabilities.push(RequiredCapability {
                capability: format!("event.{}", simple.to_ascii_lowercase()),
                need: format!("run code when {} fires", dotted_name(&event.event)),
                java_api: event.event.clone(),
                hook_hints: hints,
            });
            self.features.insert(id.clone(), feature);
            self.link_class(&listener_class, &id);
        }
    }

    // --------------------------------------------------------------- mixins

    fn mixins(&mut self) {
        let mixins = self.analysis.mixins.clone();
        for mixin in &mixins {
            for handler in &mixin.handlers {
                let member = format!("{}{}", handler.method, handler.descriptor);
                let Some(method) = self.method(&mixin.class, &member).cloned() else {
                    continue;
                };
                let name = format!("{}/{}", mixin.class, handler.method);
                let id = self.feature(FeatureKind::Mixin, Category::GameLogic, &name);
                let side = self.class(&mixin.class).map_or(Side::Unknown, |c| c.side);
                let mut feature = self.get(&id).clone();
                feature.side = side;
                // A mixin patches a method of the game. Horizon runs no Java
                // mixins, so the only routes are a hook that does the same
                // thing or a native injection pinned to one build, which
                // runs unsandboxed and needs the user's approval.
                feature.proposed_route = Route::Native;
                feature.confidence = Confidence::High;
                feature.description = format!(
                    "{} {} of {}",
                    handler.kind,
                    if handler.target_methods.is_empty() {
                        handler.method.clone()
                    } else {
                        handler.target_methods.join(", ")
                    },
                    mixin
                        .targets
                        .iter()
                        .map(|t| dotted_name(t))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                feature.inputs = inputs_of(&method);
                feature.outputs = outputs_of(&method);
                feature.state_mutations = state_mutations_of(&method);
                feature.side_effects = side_effects_of(&method, &self.analysis.index);
                feature.touch(SourceLocation {
                    file: "bytecode".to_owned(),
                    class: Some(mixin.class.clone()),
                    member: Some(member),
                    line: handler.line,
                });
                feature.note(format!(
                    "@{} on {}.{}",
                    handler.kind, mixin.class, handler.method
                ));
                if !handler.at.is_empty() {
                    feature.note(format!("injection point: {}", handler.at.join(" ")));
                }
                if handler.cancellable {
                    feature.note("cancellable: the handler may stop the patched method");
                }
                feature.note(
                    "native injection runs unsandboxed and must be pinned to one Horizon build; look for a hook first with `cargo horizon-mod hooks`",
                );
                for target in &mixin.targets {
                    feature.required_capabilities.push(RequiredCapability {
                        capability: format!("patch.{}", dotted_name(target).to_ascii_lowercase()),
                        need: format!(
                            "change what {} does at {}",
                            handler.target_methods.join(", "),
                            if handler.at.is_empty() {
                                "its own body".to_owned()
                            } else {
                                handler.at.join(" ")
                            }
                        ),
                        java_api: target.clone(),
                        // A mixin changes what a game class does for every
                        // object of it; a hook is asked for the mod's own.
                        // The target methods are Java names, not hooks.
                        hook_hints: Vec::new(),
                    });
                }
                self.features.insert(id.clone(), feature);
                self.link_class(&mixin.class, &id);
            }
        }
    }

    // ------------------------------------------------------------ API uses

    fn api_uses(&mut self) {
        let groups = [
            (
                FeatureKind::Network,
                Category::Communication,
                Route::Hooks,
                "networking",
                self.analysis.networking.clone(),
            ),
            (
                FeatureKind::Command,
                Category::Gameplay,
                Route::Hooks,
                "commands",
                self.analysis.commands.clone(),
            ),
            (
                FeatureKind::Capability,
                Category::Integration,
                Route::Hooks,
                "capabilities",
                self.analysis.capabilities.clone(),
            ),
            (
                FeatureKind::Attachment,
                Category::GameLogic,
                Route::Hooks,
                "attachments",
                self.analysis.attachments.clone(),
            ),
            (
                FeatureKind::Config,
                Category::Integration,
                Route::Hooks,
                "config",
                self.analysis.config.clone(),
            ),
            (
                FeatureKind::Reflection,
                Category::GameLogic,
                Route::Gap,
                "reflection",
                self.analysis.reflection.clone(),
            ),
            (
                FeatureKind::Other,
                Category::GameLogic,
                Route::Gap,
                "dynamic code",
                self.analysis.dynamic.clone(),
            ),
        ];
        for (kind, category, route, label, uses) in groups {
            // One feature per method that uses the API.
            let mut by_method: BTreeMap<(String, String), Vec<&crate::analysis::ApiUse>> =
                BTreeMap::new();
            for u in &uses {
                by_method
                    .entry((u.class.clone(), u.method.clone()))
                    .or_default()
                    .push(u);
            }
            for ((class, method_name), uses) in by_method {
                let Some(class_facts) = self.class(&class) else {
                    continue;
                };
                let side = class_facts.side;
                let Some(method) = class_facts
                    .methods
                    .iter()
                    .find(|m| m.name == method_name)
                    .cloned()
                else {
                    continue;
                };
                // A lambda body belongs to the method that makes the lambda.
                let owner_method = enclosing_method(&method_name)
                    .filter(|name| class_facts.methods.iter().any(|m| m.name == *name))
                    .unwrap_or(method_name.as_str());
                let name = format!("{class}.{owner_method}");
                // A class-level feature of the same kind already covers it.
                let class_level = format!("{}:{class}", kind.as_str());
                if self
                    .class_features
                    .get(&class)
                    .is_some_and(|ids| ids.contains(&class_level))
                {
                    let feature = self.get(&class_level);
                    feature.touch(SourceLocation {
                        file: "bytecode".to_owned(),
                        class: Some(class.clone()),
                        member: Some(method.id()),
                        line: method.line,
                    });
                    for u in &uses {
                        feature.note(format!("{}: {}", u.api, u.detail));
                    }
                    continue;
                }
                let id = self.feature(kind, category, &name);
                let mut feature = self.get(&id).clone();
                feature.side = side;
                feature.proposed_route = route;
                feature.description = format!("{label} in {class}.{method_name}");
                feature.inputs = inputs_of(&method);
                feature.outputs = outputs_of(&method);
                feature.state_mutations = state_mutations_of(&method);
                feature.side_effects = side_effects_of(&method, &self.analysis.index);
                feature.touch(SourceLocation {
                    file: "bytecode".to_owned(),
                    class: Some(class.clone()),
                    member: Some(method.id()),
                    line: method.line,
                });
                for u in &uses {
                    feature.note(format!("{}: {}", u.api, u.detail));
                    if feature.required_capabilities.iter().all(|c| c.java_api != u.api) {
                        feature.required_capabilities.push(RequiredCapability {
                            capability: format!("{label}.{}", simple_name(&u.api)),
                            need: u.detail.clone(),
                            java_api: u.api.clone(),
                            hook_hints: Vec::new(),
                        });
                    }
                }
                if route == Route::Gap {
                    feature.confidence = Confidence::Low;
                    feature.note(
                        "what this reaches is decided at run time and cannot be read from the bytecode",
                    );
                }
                self.features.insert(id.clone(), feature);
                self.link_class(&class, &id);
            }
        }
    }

    // --------------------------------------------------------- entry points

    fn entry_points(&mut self) {
        let classes: Vec<ClassFacts> = self.analysis.classes.clone();
        for class in &classes {
            if class.entrypoints.is_empty() {
                continue;
            }
            let id = self.feature(
                FeatureKind::EntryPoint,
                Category::GameLogic,
                &class.name,
            );
            let mut feature = self.get(&id).clone();
            feature.proposed_route = Route::Hooks;
            let names: Vec<&str> = class.entrypoints.iter().map(String::as_str).collect();
            feature.side = names
                .iter()
                .fold(Side::Unknown, |side, name| side.merge(entry_side(name)))
                .merge(class.side);
            feature.description = format!(
                "{} is the {} entry point of the mod",
                class.name,
                names.join(" and ")
            );
            // The method each loader calls; they share one when the class
            // serves several loaders.
            let mut identified = false;
            for name in &names {
                if let Some(method) = entry_member(class, name)
                    .and_then(|m| self.method(&class.name, &m))
                    .cloned()
                {
                    identified = true;
                    feature.inputs.extend(inputs_of(&method));
                    feature.outputs.extend(outputs_of(&method));
                    feature.state_mutations.extend(state_mutations_of(&method));
                    feature
                        .side_effects
                        .extend(side_effects_of(&method, &self.analysis.index));
                    feature.touch(SourceLocation {
                        file: "bytecode".to_owned(),
                        class: Some(class.name.clone()),
                        member: Some(method.id()),
                        line: method.line,
                    });
                }
                feature.note(format!(
                    "the loader calls this class as its {name} entry point"
                ));
            }
            feature.inputs.sort_by(|a, b| a.name.cmp(&b.name));
            feature.inputs.dedup();
            feature.outputs.sort_by(|a, b| a.name.cmp(&b.name));
            feature.outputs.dedup();
            feature.state_mutations.sort();
            feature.state_mutations.dedup();
            feature.side_effects.sort();
            feature.side_effects.dedup();
            if !identified {
                feature.confidence = Confidence::Medium;
                feature.note("the method the loader calls was not identified");
            }
            // Everything the class sets up in its own static initialiser
            // or fields belongs to the entry point.
            let owned = self.class_features.get(&class.name).cloned().unwrap_or_default();
            for owner in owned {
                feature.depends_on(owner);
            }
            self.features.insert(id.clone(), feature);
        }
    }

    // ------------------------------------------------------------- linking

    /// Links features to the features whose code they call.
    fn link_members(&mut self) {
        // `class.member` -> the features implemented there.
        let mut by_member: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for feature in self.features.values() {
            for source in &feature.source {
                if let (Some(class), Some(member)) = (&source.class, &source.member) {
                    by_member
                        .entry(format!("{class}.{member}"))
                        .or_default()
                        .push(feature.id.clone());
                }
            }
        }
        let mut edges: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for edge in &self.analysis.call_graph {
            // A lambda or method reference made in a method is not called
            // by it: it is handed to the game, which calls it later. The
            // function has its own feature.
            if edge.dynamic {
                continue;
            }
            edges
                .entry(format!("{}.{}", edge.from_class, edge.from_method))
                .or_default()
                .push(format!("{}.{}", edge.to_class, edge.to_method));
        }
        let ids: Vec<String> = self.features.keys().cloned().collect();
        for id in ids {
            let feature = self.features[&id].clone();
            let mut seen: BTreeSet<String> = BTreeSet::new();
            let mut queue: VecDeque<(String, usize)> = VecDeque::new();
            // Features implemented in the same method are siblings, not
            // dependencies of each other.
            let mut own_members: BTreeSet<String> = BTreeSet::new();
            for source in &feature.source {
                if let (Some(class), Some(member)) = (&source.class, &source.member) {
                    let key = format!("{class}.{member}");
                    own_members.insert(key.clone());
                    queue.push_back((key, 0));
                }
            }
            let mut reached: Vec<String> = Vec::new();
            while let Some((member, depth)) = queue.pop_front() {
                if !seen.insert(member.clone()) {
                    continue;
                }
                if let Some(callees) = edges.get(&member) {
                    if depth < MAX_CALL_DEPTH {
                        for callee in callees {
                            queue.push_back((callee.clone(), depth + 1));
                        }
                    }
                }
                if !own_members.contains(&member) {
                    if let Some(owners) = by_member.get(&member) {
                        for owner in owners {
                            if owner != &id && !reached.contains(owner) {
                                reached.push(owner.clone());
                            }
                        }
                    }
                }
            }
            let feature = self.get(&id);
            for owner in reached {
                feature.depends_on(owner);
            }
        }
    }

    /// Links data features to the blocks and items they name.
    fn link_references(&mut self) {
        let content_ids: BTreeSet<String> = self
            .features
            .values()
            .filter(|f| matches!(f.kind, FeatureKind::Block | FeatureKind::Item))
            .map(|f| f.name.clone())
            .collect();
        if content_ids.is_empty() {
            return;
        }
        let entries: Vec<ResourceEntry> = self
            .loaded
            .resources
            .iter()
            .filter(|r| {
                r.root == ResourceRoot::Data
                    && r.path.ends_with(".json")
                    && !matches!(r.kind, ResourceKind::Tag)
            })
            .cloned()
            .collect();
        let mut unreadable: Vec<(String, String)> = Vec::new();
        for entry in entries {
            let ns = entry.namespace.clone().unwrap_or_default();
            let rel = entry.relative.clone().unwrap_or_default();
            let stem = rel.strip_suffix(".json").unwrap_or(&rel);
            let name = match entry.kind {
                ResourceKind::Recipe
                | ResourceKind::LootTable
                | ResourceKind::Advancement
                | ResourceKind::Structure
                | ResourceKind::Dimension
                | ResourceKind::DimensionType => format!("{ns}:{}", strip_first(stem)),
                ResourceKind::Worldgen => format!("{ns}:{}", strip_first(stem)),
                ResourceKind::BiomeModifier => {
                    format!("{ns}:{}", strip_first(strip_first(stem)))
                }
                _ => format!("{ns}:{stem}"),
            };
            let candidates: Vec<String> = self
                .features
                .values()
                .filter(|f| {
                    f.name == name
                        && matches!(
                            f.kind,
                            FeatureKind::Recipe
                                | FeatureKind::LootTable
                                | FeatureKind::Advancement
                                | FeatureKind::Structure
                                | FeatureKind::Worldgen
                                | FeatureKind::Other
                        )
                })
                .map(|f| f.id.clone())
                .collect();
            if candidates.is_empty() {
                continue;
            }
            let text = match self.loaded.read_resource_text(&entry.path, self.limits) {
                Ok(text) => text,
                Err(e) => {
                    unreadable.push((entry.path.clone(), e.to_string()));
                    continue;
                }
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                // Not JSON: nothing to follow.
                continue;
            };
            let mut ids = Vec::new();
            collect_ids(&value, &content_ids, &mut ids);
            let targets = self.targets_of(&ids);
            // A placed feature names the feature it places, by registry id:
            // `ns:ruby_vein` is the file `worldgen/feature/ruby_vein.json`.
            let mut named = Vec::new();
            collect_key(&value, "feature", &mut named);
            let worldgen: Vec<(String, String)> = named
                .iter()
                .filter_map(|reference| {
                    let (ns, path) = reference.split_once(':')?;
                    let id = format!("worldgen:{ns}:feature/{path}");
                    self.features
                        .contains_key(&id)
                        .then(|| (reference.clone(), id))
                })
                .collect();
            for id in candidates {
                let feature = self.get(&id);
                for (reference, target) in &targets {
                    feature.depends_on(target.clone());
                    feature.note(format!("{} names {reference}", entry.path));
                }
                for (reference, target) in &worldgen {
                    feature.depends_on(target.clone());
                    feature.note(format!("{} places {reference}", entry.path));
                }
            }
        }
        // Tags name their members directly.
        let tags: Vec<ResourceEntry> = self
            .loaded
            .resources_of(ResourceKind::Tag)
            .cloned()
            .collect();
        for entry in tags {
            let ns = entry.namespace.clone().unwrap_or_default();
            let rel = entry.relative.clone().unwrap_or_default();
            let stem = rel.strip_suffix(".json").unwrap_or(&rel);
            let name = format!("{ns}:{}", strip_first(stem));
            let id = format!("tag:{name}");
            if !self.features.contains_key(&id) {
                continue;
            }
            let Ok(text) = self.loaded.read_resource_text(&entry.path, self.limits) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let mut ids = Vec::new();
            collect_ids(&value, &content_ids, &mut ids);
            let targets = self.targets_of(&ids);
            let feature = self.get(&id);
            for (reference, target) in &targets {
                feature.depends_on(target.clone());
                feature.note(format!("{} lists {reference}", entry.path));
            }
        }
        for (path, message) in unreadable {
            self.analysis_note("resource_unreadable", path, message);
        }
    }

    /// The block and item features with these names, as `(name, id)`.
    fn targets_of(&self, names: &[String]) -> Vec<(String, String)> {
        names
            .iter()
            .filter_map(|name| {
                self.features
                    .values()
                    .find(|f| {
                        &f.name == name
                            && matches!(f.kind, FeatureKind::Block | FeatureKind::Item)
                    })
                    .map(|f| (name.clone(), f.id.clone()))
            })
            .collect()
    }

    fn analysis_note(&mut self, kind: &str, subject: String, message: String) {
        // Kept out of the feature map on purpose: these are collected into
        // the IR's uncertainty list in `finish`.
        self.pending_notes
            .push(crate::analysis::Uncertainty {
                kind: kind.to_owned(),
                subject,
                message,
            });
    }

    // -------------------------------------------------------------- finish

    fn finish(self, generator: Generator) -> JavaHorizonIr {
        let mut uncertainties: Vec<crate::analysis::Uncertainty> =
            self.analysis.uncertainties.clone();
        uncertainties.extend(self.pending_notes);
        let mut features: Vec<Feature> = self.features.into_values().collect();
        for f in &mut features {
            f.depends_on.sort();
            f.evidence.dedup();
        }
        features.sort_by(|a, b| a.id.cmp(&b.id));

        // Attach each uncertainty to the feature it is about, when one is.
        let mut ir_uncertainties = Vec::new();
        for u in uncertainties {
            let subject_class = u
                .subject
                .split('.')
                .next()
                .unwrap_or(&u.subject)
                .to_owned();
            let feature = features
                .iter()
                .find(|f| {
                    f.source.iter().any(|s| {
                        s.class.as_deref().is_some_and(|c| {
                            c == subject_class || u.subject.starts_with(&format!("{c}."))
                        })
                    })
                })
                .map(|f| f.id.clone());
            ir_uncertainties.push(IrUncertainty {
                kind: u.kind,
                subject: u.subject,
                message: u.message,
                feature,
            });
        }

        let metadata = &self.loaded.metadata;
        let mut dependencies = Vec::new();
        let declared_in = metadata
            .sources
            .first()
            .cloned()
            .unwrap_or_else(|| "metadata".to_owned());
        if let Some(minecraft) = &metadata.minecraft {
            dependencies.push(IrDependency {
                id: "minecraft".to_owned(),
                kind: "required".to_owned(),
                version_range: Some(minecraft.clone()),
                side: None,
                role: "platform".to_owned(),
                declared_in: declared_in.clone(),
            });
        }
        if let Some(java) = &metadata.java {
            dependencies.push(IrDependency {
                id: "java".to_owned(),
                kind: "required".to_owned(),
                version_range: Some(java.clone()),
                side: None,
                role: "platform".to_owned(),
                declared_in: declared_in.clone(),
            });
        }
        if let Some(version) = &metadata.platform_version {
            let id = match metadata.loader {
                crate::metadata::Loader::Fabric => "fabricloader",
                crate::metadata::Loader::Quilt => "quilt_loader",
                crate::metadata::Loader::Forge => "forge",
                crate::metadata::Loader::NeoForge => "neoforge",
                _ => "loader",
            };
            dependencies.push(IrDependency {
                id: id.to_owned(),
                kind: "required".to_owned(),
                version_range: Some(version.clone()),
                side: None,
                role: "platform".to_owned(),
                declared_in: declared_in.clone(),
            });
        }
        for d in &metadata.dependencies {
            let role = if PLATFORM_IDS.contains(&d.id.as_str()) {
                "platform"
            } else if LIBRARY_IDS.contains(&d.id.as_str()) {
                "library"
            } else {
                "mod"
            };
            dependencies.push(IrDependency {
                id: d.id.clone(),
                kind: d.kind.as_str().to_owned(),
                version_range: d.version_range.clone(),
                side: d.side,
                role: role.to_owned(),
                declared_in: declared_in.clone(),
            });
        }

        let java_bytecode = self
            .analysis
            .classes
            .iter()
            .filter(|c| c.parse_error.is_none())
            .map(|c| c.java_major)
            .max();
        let side = metadata.environment.merge(self.analysis.side);
        let source = SourceMod {
            file: self
                .loaded
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            sha256: self.loaded.sha256.clone(),
            loader: metadata.loader.as_str().to_owned(),
            id: metadata.id.clone(),
            name: metadata.name.clone(),
            version: metadata.version.clone(),
            license: metadata.license.clone(),
            authors: metadata.authors.clone(),
            minecraft: metadata.minecraft.clone(),
            java: metadata.java.clone(),
            java_bytecode,
            java_release: java_bytecode.and_then(|major| (major >= 45).then(|| major - 44)),
            side,
            classes: self.loaded.classes.len(),
            resources: self
                .loaded
                .resource_counts()
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
            refused_paths: self.loaded.refused_paths.clone(),
        };
        let mut ir = JavaHorizonIr {
            ir_version: IR_VERSION,
            generator,
            source,
            features,
            dependencies,
            uncertainties: ir_uncertainties,
            totals: Default::default(),
        };
        ir.recount();
        ir
    }
}

/// The name of a data file without its extension.
fn strip_extension(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// The name of a data file without its first directory: `recipes/a/b` -> `a/b`.
fn strip_first(path: &str) -> &str {
    path.split_once('/').map_or(path, |(_, rest)| rest)
}

/// The method a lambda body belongs to: `lambda$onInitialize$0` belongs to
/// `onInitialize`, `lambda$static$0` to `<clinit>`.
fn enclosing_method(method: &str) -> Option<&str> {
    let rest = method.strip_prefix("lambda$")?;
    let name = rest.split('$').next()?;
    if name == "static" {
        Some("<clinit>")
    } else if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

/// Splits `class.name(descriptor)` into its class and `name(descriptor)`.
fn split_member(text: &str) -> Option<(String, String)> {
    let open = text.find('(')?;
    let (head, descriptor) = text.split_at(open);
    let (class, name) = head.rsplit_once('.')?;
    Some((class.to_owned(), format!("{name}{descriptor}")))
}

fn inputs_of(method: &MethodFacts) -> Vec<Io> {
    method
        .parameter_types()
        .into_iter()
        .enumerate()
        .map(|(i, java_type)| Io {
            name: format!("arg{i}"),
            java_type,
        })
        .collect()
}

fn outputs_of(method: &MethodFacts) -> Vec<Io> {
    let (_, ret) = crate::classfile::parse_method_descriptor(&method.descriptor);
    if ret == "V" {
        Vec::new()
    } else {
        vec![Io {
            name: "return".to_owned(),
            java_type: ret,
        }]
    }
}

/// The fields a method writes.
fn state_mutations_of(method: &MethodFacts) -> Vec<String> {
    let mut out: Vec<String> = method
        .field_refs
        .iter()
        .filter(|f| {
            matches!(
                f.kind,
                crate::analysis::FieldRefKind::PutField | crate::analysis::FieldRefKind::PutStatic
            )
        })
        .map(|f| format!("{}.{}", f.owner, f.name))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The calls a method makes outside the mod and outside the JDK: the game
/// and the loader APIs it changes something through.
fn side_effects_of(
    method: &MethodFacts,
    own: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut out: Vec<String> = method
        .calls
        .iter()
        .filter(|c| {
            !own.contains_key(&c.owner)
                && !c.owner.starts_with("java/")
                && !c.owner.starts_with("javax/")
                && !c.owner.starts_with("org/spongepowered/asm/mixin")
        })
        .map(|c| format!("{}.{}", c.owner, c.name))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn registry_to_feature(registry: Option<&str>) -> Option<FeatureKind> {
    Some(match registry? {
        "BLOCK" | "block_behaviour" => FeatureKind::Block,
        "ITEM" | "item_behaviour" => FeatureKind::Item,
        "block_entity" => FeatureKind::BlockEntity,
        "entity" => FeatureKind::Entity,
        "menu" => FeatureKind::Menu,
        "screen" => FeatureKind::Screen,
        "renderer" => FeatureKind::Renderer,
        "recipe" => FeatureKind::Recipe,
        "worldgen" => FeatureKind::Worldgen,
        _ => return None,
    })
}

fn game_kind_to_feature(kind: Option<&str>) -> Option<FeatureKind> {
    Some(match kind? {
        "block_entity" => FeatureKind::BlockEntity,
        "entity" => FeatureKind::Entity,
        "menu" => FeatureKind::Menu,
        "screen" => FeatureKind::Screen,
        "renderer" => FeatureKind::Renderer,
        "block_behaviour" => FeatureKind::Block,
        "item_behaviour" => FeatureKind::Item,
        _ => return None,
    })
}

/// The category of an event handler, from the event's package and name.
fn event_category(event: &str) -> Category {
    let lower = event.to_ascii_lowercase();
    if event.contains("/client/") {
        Category::Client
    } else if lower.contains("network")
        || lower.contains("payload")
        || lower.contains("packet")
    {
        Category::Communication
    } else if lower.contains("config") {
        Category::Integration
    } else if lower.contains("tickevent") || lower.contains("tickevents") {
        Category::GameLogic
    } else {
        Category::Gameplay
    }
}

/// The method a loader calls for an entry point of this name.
fn entry_member(class: &ClassFacts, name: &str) -> Option<String> {
    let candidates: &[&str] = match name {
        "main" | "init" => &["onInitialize", "init"],
        "client" | "client_init" => &["onInitializeClient", "initClient"],
        "server" | "server_init" => &["onInitializeServer", "initServer"],
        "mod" => &["<init>"],
        _ => &[],
    };
    for candidate in candidates {
        if let Some(m) = class
            .methods
            .iter()
            .find(|m| m.name == *candidate && !m.is_synthetic())
        {
            return Some(m.id());
        }
    }
    // A constructor for a mod class, otherwise the first public method.
    if name == "mod" {
        return None;
    }
    class
        .methods
        .iter()
        .find(|m| m.access & 0x0001 != 0 && m.name != "<init>" && !m.is_synthetic())
        .map(MethodFacts::id)
}

fn entry_side(name: &str) -> Side {
    match name {
        "client" | "client_init" | "client_early" => Side::Client,
        "server" | "server_init" => Side::Server,
        _ => Side::Both,
    }
}

/// Collects the strings in a JSON value that name one of `ids`.
fn collect_ids(value: &Value, ids: &BTreeSet<String>, out: &mut Vec<String>) {
    match value {
        Value::String(s) => {
            let s = s.strip_prefix('#').unwrap_or(s);
            if ids.contains(s) && !out.iter().any(|x| x == s) {
                out.push(s.to_owned());
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_ids(item, ids, out);
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                collect_ids(item, ids, out);
            }
        }
        _ => {}
    }
}

/// Collects the string values of one object key, at any depth.
fn collect_key(value: &Value, key: &str, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                if k == key {
                    if let Value::String(s) = v {
                        if !out.contains(s) {
                            out.push(s.clone());
                        }
                    }
                }
                collect_key(v, key, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_key(item, key, out);
            }
        }
        _ => {}
    }
}

/// Whether a feature is content that is still waiting to be generated.
pub fn is_pending_content(feature: &Feature) -> bool {
    feature.category == Category::Content
        && feature.conversion == ConversionStatus::Pending
        && feature.tests == TestStatus::NotRun
}
