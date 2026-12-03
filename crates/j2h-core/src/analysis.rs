//! Module B (part 2) and Module C: what a mod's code does, from its class files.
//!
//! Everything here is read from bytecode by rule. Nothing is decompiled and
//! nothing is run: a class file is parsed, its instructions are walked, and the
//! facts that matter for a port are recorded with the evidence that produced
//! them.
//!
//! The rules cover the four Java ecosystems:
//!
//! - **Events**: `@SubscribeEvent` methods (Forge, NeoForge), bus listeners
//!   added as method references or lambdas (`EVENT_BUS.addListener(this::f)`),
//!   Fabric and Quilt `Event<T>` fields, and callback interfaces with a static
//!   `register`.
//! - **Mixins**: `@Mixin` classes and their injectors.
//! - **Registrations**: `Registry.register`, `DeferredRegister`, and game
//!   objects built with `new`.
//! - **The rest**: networking, commands, capabilities, attachments, config,
//!   reflection and dynamic code, each with the API that was touched.
//!
//! Where a rule cannot be sure (a generic type that is not in the bytecode, a
//! reflective call, a class file that does not parse), the fact is kept with a
//! lower confidence and an [`Uncertainty`] is recorded. Nothing is guessed
//! silently.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::classfile::{BootstrapMethod, ClassFile, ConstantPool, Cp, Method, parse_method_descriptor};
use crate::metadata::Side;
use crate::stackty::{self, InvokeKind, Value as StackValue};

/// How sure a rule is about a fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// Read directly from a descriptor, an annotation or a class name.
    High,
    /// Read through a generic signature or a nearby instruction.
    Medium,
    /// A heuristic: the fact is recorded so a person can check it.
    Low,
}

/// What a game class is, by its package and name (Mojang's names, which the
/// game has shipped since 26.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameKind {
    BlockBehaviour,
    BlockEntity,
    ItemBehaviour,
    Menu,
    Entity,
    Screen,
    Renderer,
    Worldgen,
    Recipe,
    Effect,
    Enchantment,
    Particle,
    Command,
    Network,
    /// A game class under intermediary or SRG names: what it does cannot be read.
    Unread,
    Other,
}

impl GameKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BlockBehaviour => "block_behaviour",
            Self::BlockEntity => "block_entity",
            Self::ItemBehaviour => "item_behaviour",
            Self::Menu => "menu",
            Self::Entity => "entity",
            Self::Screen => "screen",
            Self::Renderer => "renderer",
            Self::Worldgen => "worldgen",
            Self::Recipe => "recipe",
            Self::Effect => "effect",
            Self::Enchantment => "enchantment",
            Self::Particle => "particle",
            Self::Command => "command",
            Self::Network => "network",
            Self::Unread => "unread",
            Self::Other => "other",
        }
    }
}

/// The `Registries` field a registry of this kind is held in, where the
/// name is the one the game uses. `None` for the kinds that have no registry
/// or whose field name is not certain.
fn registry_field(kind: GameKind) -> Option<&'static str> {
    Some(match kind {
        GameKind::BlockBehaviour => "BLOCK",
        GameKind::ItemBehaviour => "ITEM",
        GameKind::BlockEntity => "BLOCK_ENTITY_TYPE",
        GameKind::Entity => "ENTITY_TYPE",
        _ => return None,
    })
}

/// Classifies a `net/minecraft` class by package and name.
pub fn game_kind(name: &str) -> Option<GameKind> {
    let rest = name.strip_prefix("net/minecraft/")?;
    if rest.starts_with("class_") {
        return Some(GameKind::Unread);
    }
    let (package, simple) = rest.rsplit_once('/').unwrap_or(("", rest));
    Some(match package {
        "world/level/block/entity" => GameKind::BlockEntity,
        p if p.starts_with("world/level/block") => GameKind::BlockBehaviour,
        "world/inventory" if simple.ends_with("Menu") => GameKind::Menu,
        p if p.starts_with("world/inventory") => GameKind::Menu,
        p if p.starts_with("world/entity") => GameKind::Entity,
        p if p.starts_with("world/item/crafting") => GameKind::Recipe,
        p if p.starts_with("world/item/enchantment") => GameKind::Enchantment,
        p if p.starts_with("world/item") => GameKind::ItemBehaviour,
        p if p.starts_with("world/level/levelgen") => GameKind::Worldgen,
        "world/effect" => GameKind::Effect,
        p if p.starts_with("client/gui/screens") || p.starts_with("client/gui/components") => {
            GameKind::Screen
        }
        p if p.starts_with("client/renderer") || p.starts_with("client/model") => GameKind::Renderer,
        p if p.starts_with("client/particle") || p.starts_with("core/particles") => {
            GameKind::Particle
        }
        p if p.starts_with("commands") => GameKind::Command,
        p if p.starts_with("network") => GameKind::Network,
        _ => GameKind::Other,
    })
}

/// An annotation, with its element values flattened to strings. A class
/// constant keeps its descriptor form (`Lnet/minecraft/world/level/block/Block;`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnotationFacts {
    pub type_name: String,
    pub values: BTreeMap<String, Vec<String>>,
}

impl AnnotationFacts {
    fn from(a: &crate::classfile::Annotation) -> Self {
        let mut values = BTreeMap::new();
        for (name, v) in &a.values {
            let mut out = Vec::new();
            v.strings(&mut out);
            values.insert(name.clone(), out);
        }
        Self {
            type_name: a.type_name().to_owned(),
            values,
        }
    }

    pub fn get(&self, key: &str) -> &[String] {
        self.values.get(key).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Class constants of an element, as internal names.
    pub fn classes(&self, key: &str) -> Vec<String> {
        self.get(key)
            .iter()
            .filter_map(|s| s.strip_prefix('L')?.strip_suffix(';').map(str::to_owned))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallKind {
    Virtual,
    Special,
    Static,
    Interface,
    Dynamic,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallRef {
    pub owner: String,
    pub name: String,
    pub descriptor: String,
    pub kind: CallKind,
    /// The instruction's offset in the method's code.
    pub offset: u32,
    /// What is known of the receiver, for calls that have one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receiver: Option<StackValue>,
    /// The arguments, with what is known of each: a type, a string literal
    /// or a number literal.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub args: Vec<StackValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldRefKind {
    GetStatic,
    PutStatic,
    GetField,
    PutField,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldRef {
    pub owner: String,
    pub name: String,
    pub descriptor: String,
    pub kind: FieldRefKind,
    /// The instruction's offset in the method's code.
    pub offset: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u16>,
}

/// An `invokedynamic` call site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndySite {
    /// The call site's name and descriptor (`run:()Ljava/util/function/Consumer;`).
    pub name: String,
    pub descriptor: String,
    /// The bootstrap method (`java/lang/invoke/LambdaMetafactory.metafactory`).
    pub bootstrap_owner: String,
    pub bootstrap_name: String,
    /// The method the call site points at (a lambda body or a method reference),
    /// when the bootstrap has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub impl_owner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub impl_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub impl_descriptor: Option<String>,
    /// The descriptor of the functional interface method the call site
    /// implements, from the bootstrap method (`(Levent;)V`). Its first
    /// parameter is what the listener receives.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sam_descriptor: Option<String>,
    /// The instruction's offset in the method's code.
    pub offset: u32,
    /// The arguments captured by the call site, with what is known of each.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub args: Vec<StackValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u16>,
}

impl IndySite {
    /// The first parameter type of the implementation method.
    pub fn impl_first_param(&self) -> Option<String> {
        let desc = self.impl_descriptor.as_deref()?;
        parse_method_descriptor(desc).0.into_iter().next()
    }

    /// The type the call site produces (the functional interface).
    pub fn produced_type(&self) -> Option<String> {
        let (_, ret) = parse_method_descriptor(&self.descriptor);
        (!ret.is_empty() && ret != "V").then_some(ret)
    }

    /// The type the listener receives: the first parameter of the functional
    /// interface method.
    pub fn sam_first_param(&self) -> Option<String> {
        let descriptor = self.sam_descriptor.as_deref()?;
        parse_method_descriptor(descriptor).0.into_iter().next()
    }

    /// The functional interface itself: the return type of its method.
    pub fn sam_type(&self) -> Option<String> {
        let descriptor = self.sam_descriptor.as_deref()?;
        let (_, ret) = parse_method_descriptor(descriptor);
        (!ret.is_empty() && ret != "V").then_some(ret)
    }

    pub fn is_lambda(&self) -> bool {
        self.bootstrap_owner == "java/lang/invoke/LambdaMetafactory"
    }

    pub fn is_string_concat(&self) -> bool {
        self.bootstrap_owner == "java/lang/invoke/StringConcatFactory"
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodFacts {
    pub name: String,
    pub descriptor: String,
    pub access: u16,
    pub annotations: Vec<AnnotationFacts>,
    pub has_code: bool,
    pub instructions: usize,
    /// Conditional and unconditional jumps plus switches.
    pub branches: usize,
    /// Caught types of the exception table.
    pub handlers: Vec<String>,
    pub calls: Vec<CallRef>,
    pub field_refs: Vec<FieldRef>,
    pub type_refs: Vec<String>,
    /// `new` instructions: offset and the class instantiated.
    pub new_sites: Vec<(u32, String)>,
    /// `getstatic` reads: offset and `owner.name`.
    pub static_loads: Vec<(u32, String)>,
    /// `putstatic` writes: offset and `owner.name`.
    pub static_stores: Vec<(u32, String)>,
    pub indy: Vec<IndySite>,
    /// String constants loaded by the method, with their code offsets.
    pub string_sites: Vec<(u32, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u16>,
}

impl MethodFacts {
    pub fn has_annotation(&self, type_name: &str) -> bool {
        self.annotations.iter().any(|a| a.type_name == type_name)
    }

    pub fn calls_to<'a>(
        &'a self,
        owner: &'a str,
        name: &'a str,
    ) -> impl Iterator<Item = &'a CallRef> + 'a {
        self.calls
            .iter()
            .filter(move |c| c.owner == owner && c.name == name)
    }

    /// The method's parameter types: class types by internal name, primitives
    /// and array dimensions as written.
    pub fn parameter_types(&self) -> Vec<String> {
        parse_method_descriptor(&self.descriptor).0
    }

    /// The class whose constructor finished last before `offset`, among the
    /// classes the method instantiated with `new`. This is the object an
    /// expression such as `new Block(new Block.Properties())` produces: the
    /// inner object is built first, the outer one last.
    pub fn constructed_before(&self, offset: u32) -> Option<&str> {
        self.calls
            .iter()
            .filter(|c| c.name == "<init>" && c.kind == CallKind::Special && c.offset < offset)
            .rev()
            .find(|c| {
                self.new_sites
                    .iter()
                    .any(|(o, n)| *o < c.offset && n == &c.owner)
            })
            .map(|c| c.owner.as_str())
    }

    /// The string constants the method loads, in code order.
    pub fn strings(&self) -> Vec<String> {
        self.string_sites.iter().map(|(_, s)| s.clone()).collect()
    }

    /// The class named by a descriptor type, without array dimensions.
    /// Primitives are a single character and name nothing.
    fn class_of_type(t: &str) -> Option<&str> {
        let t = t.trim_start_matches('[');
        // Method descriptors from `parse_method_descriptor` are already
        // internal names; field descriptors are `Lname;`.
        let t = t.strip_prefix('L').and_then(|s| s.strip_suffix(';')).unwrap_or(t);
        (t.len() > 1).then_some(t)
    }

    /// Every class the method's own signature names.
    pub fn signature_classes(&self) -> Vec<String> {
        let (params, ret) = parse_method_descriptor(&self.descriptor);
        params
            .iter()
            .chain(std::iter::once(&ret))
            .filter_map(|t| Self::class_of_type(t).map(str::to_owned))
            .collect()
    }

    pub fn is_static(&self) -> bool {
        self.access & 0x0008 != 0
    }

    pub fn is_native(&self) -> bool {
        self.access & 0x0100 != 0
    }

    pub fn is_synthetic(&self) -> bool {
        self.access & 0x1000 != 0
    }

    /// `(name, descriptor)` of the method, as a stable id.
    pub fn id(&self) -> String {
        format!("{}{}", self.name, self.descriptor)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldFacts {
    pub name: String,
    pub descriptor: String,
    pub access: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    pub annotations: Vec<AnnotationFacts>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassFacts {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub super_name: Option<String>,
    pub interfaces: Vec<String>,
    pub access: u16,
    pub java_major: u16,
    pub annotations: Vec<AnnotationFacts>,
    pub fields: Vec<FieldFacts>,
    pub methods: Vec<MethodFacts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_file: Option<String>,
    /// The class this one is nested in, from `InnerClasses`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outer: Option<String>,
    /// Methods that replace a method of a game class or interface.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub overrides: Vec<Override>,
    /// The first class in the superclass chain that the mod does not contain.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_super: Option<String>,
    /// What that class is, when it is a game class.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_kind: Option<GameKind>,
    /// The game kind of an implemented game interface (a renderer, a menu).
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub game_interfaces: Vec<String>,
    pub side: Side,
    /// The entry points this class implements, by name (`main`, `client`,
    /// `init`, `mod`, ...). A class can serve several.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub entrypoints: Vec<String>,
    /// The id in a `@Mod` annotation (Forge, NeoForge).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mod_id: Option<String>,
    /// Set when the class file could not be parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parse_error: Option<String>,
}

impl ClassFacts {
    pub fn has_annotation(&self, type_name: &str) -> bool {
        self.annotations.iter().any(|a| a.type_name == type_name)
    }

    pub fn method(&self, name: &str, descriptor: &str) -> Option<&MethodFacts> {
        self.methods
            .iter()
            .find(|m| m.name == name && m.descriptor == descriptor)
    }

    pub fn field(&self, name: &str) -> Option<&FieldFacts> {
        self.fields.iter().find(|f| f.name == name)
    }

    pub fn is_interface(&self) -> bool {
        self.access & 0x0200 != 0
    }

    pub fn is_synthetic(&self) -> bool {
        self.access & 0x1000 != 0
    }
}

/// A method of the mod that replaces a method of a game class.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Override {
    pub name: String,
    pub descriptor: String,
    /// The class of the game where the replaced method was found, when the
    /// game class was available to the analyzer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherited_from: Option<String>,
    pub confidence: Confidence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventMechanism {
    /// `@SubscribeEvent` on a method (Forge, NeoForge).
    SubscribeEvent,
    /// `EVENT_BUS.addListener(this::method)` or a lambda.
    BusListener,
    /// A Fabric `Event<T>` field's `register`.
    FabricEvent,
    /// A Quilt `Event<T>` field's `register`.
    QuiltEvent,
    /// A callback interface's static `register`.
    StaticRegister,
}

/// One event a mod listens to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventSubscription {
    /// The event type's internal name, or `owner.field` when the generic type
    /// is not in the bytecode.
    pub event: String,
    pub mechanism: EventMechanism,
    /// The method the call is made from.
    pub class: String,
    pub method: String,
    pub descriptor: String,
    /// The method that runs when the event fires, as `class.name(descriptor)`,
    /// when it is not the method the call is made from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listener: Option<String>,
    /// Whether the handler cancels or replaces the event's outcome.
    pub mutates_outcome: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u16>,
    pub confidence: Confidence,
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixinHandler {
    /// `Inject`, `Redirect`, `ModifyArg`, `Overwrite`, ...
    pub kind: String,
    pub method: String,
    pub descriptor: String,
    pub target_methods: Vec<String>,
    /// The `@At` values, flattened (`HEAD`, `INVOKE`, a target descriptor...).
    pub at: Vec<String>,
    pub cancellable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixinInfo {
    pub class: String,
    /// The game or mod classes the mixin patches.
    pub targets: Vec<String>,
    pub handlers: Vec<MixinHandler>,
    pub shadows: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistrationKind {
    /// `Registry.register(Registries.X, id, value)`.
    RegistryRegister,
    /// `DeferredRegister.create(registry, modid)`.
    DeferredRegister,
    /// `deferredRegister.register("name", supplier)`.
    DeferredRegisterEntry,
    /// `new` of a class that extends a game block, item, block entity...
    GameObject,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    pub kind: RegistrationKind,
    /// The registry's field name (`BLOCK`, `ITEM`) or its type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
    /// The static field the registered value was read from, when it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_field: Option<String>,
    /// The id, as far as the bytecode shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_class: Option<String>,
    pub class: String,
    pub method: String,
    /// The code offset of the call that registers.
    pub offset: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u16>,
    pub confidence: Confidence,
    pub evidence: String,
}

/// A use of an API that belongs to one category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiUse {
    pub category: String,
    /// The API class or member that was touched.
    pub api: String,
    pub class: String,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u16>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uncertainty {
    pub kind: String,
    pub subject: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiUsage {
    /// Distinct classes of this API the mod names.
    pub classes: BTreeSet<String>,
    /// Distinct members of this API the mod calls or reads.
    pub members: BTreeSet<String>,
    pub side: Side,
}

/// A call from one method of the mod to another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CallEdge {
    pub from_class: String,
    pub from_method: String,
    pub to_class: String,
    pub to_method: String,
    /// True when the edge is a lambda or a method reference made at a
    /// dynamic call site. The target is not called at that point: the
    /// function object is created there and called later by whoever gets it.
    pub dynamic: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Analysis {
    pub classes: Vec<ClassFacts>,
    /// Internal name to index in `classes`.
    #[serde(skip)]
    pub index: BTreeMap<String, usize>,
    /// Calls between the mod's own methods.
    pub call_graph: Vec<CallEdge>,
    /// Per class of the mod: the classes outside it that it names.
    pub class_dependencies: BTreeMap<String, BTreeSet<String>>,
    /// Per API root (`minecraft`, `fabric`, `forge`, `neoforge`, `quilt`,
    /// `mixin`, `java`, ...): what is used.
    pub api_usage: BTreeMap<String, ApiUsage>,
    pub events: Vec<EventSubscription>,
    pub mixins: Vec<MixinInfo>,
    /// Refmap files named by the mixin configs.
    pub mixin_refmaps: Vec<String>,
    pub registrations: Vec<Registration>,
    pub networking: Vec<ApiUse>,
    pub commands: Vec<ApiUse>,
    pub capabilities: Vec<ApiUse>,
    pub attachments: Vec<ApiUse>,
    pub config: Vec<ApiUse>,
    pub reflection: Vec<ApiUse>,
    pub dynamic: Vec<ApiUse>,
    pub uncertainties: Vec<Uncertainty>,
    /// Classes the mod names that are neither its own nor in the dependency
    /// jars given to the analyzer.
    pub unresolved_classes: BTreeSet<String>,
    pub side: Side,
    /// True when a dependency jar supplied the generic signatures.
    pub dependency_classes: usize,
}

impl Analysis {
    /// Rebuilds the index of class names. The index is not serialized, so a
    /// report read back from JSON has to rebuild it before anything looks a
    /// class up by name.
    pub fn reindex(&mut self) {
        self.index = self
            .classes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.name.clone(), i))
            .collect();
    }
}

/// One class file to analyze.
pub struct Input<'a> {
    pub name: &'a str,
    pub bytes: &'a [u8],
}

const SUBSCRIBE_EVENTS: [&str; 2] = [
    "net/neoforged/bus/api/SubscribeEvent",
    "net/minecraftforge/eventbus/api/SubscribeEvent",
];

const MIXIN_ANNOTATION: &str = "org/spongepowered/asm/mixin/Mixin";

const MOD_ANNOTATIONS: [&str; 2] = [
    "net/neoforged/fml/common/Mod",
    "net/minecraftforge/fml/common/Mod",
];

const MIXIN_INJECTORS: [&str; 12] = [
    "Inject",
    "Redirect",
    "ModifyArg",
    "ModifyArgs",
    "ModifyVariable",
    "ModifyConstant",
    "ModifyExpressionValue",
    "ModifyReturnValue",
    "WrapOperation",
    "WrapWithCondition",
    "WrapMethod",
    "Overwrite",
];

const FABRIC_EVENT: &str = "net/fabricmc/fabric/api/event/Event";
const QUILT_EVENT: &str = "org/quiltmc/qsl/base/api/event/Event";

fn simple_name(internal: &str) -> &str {
    internal.rsplit('/').next().unwrap_or(internal)
}

fn class_of_descriptor(desc: &str) -> Option<&str> {
    desc.strip_prefix('L')?.strip_suffix(';')
}

fn api_root(class: &str) -> &'static str {
    if class.starts_with("net/minecraft/") {
        "minecraft"
    } else if class.starts_with("net/fabricmc/") {
        "fabric"
    } else if class.starts_with("net/minecraftforge/") {
        "forge"
    } else if class.starts_with("net/neoforged/") {
        "neoforge"
    } else if class.starts_with("org/quiltmc/") {
        "quilt"
    } else if class.starts_with("org/spongepowered/asm/mixin") {
        "mixin"
    } else if class.starts_with("java/") || class.starts_with("javax/") {
        "java"
    } else if class.starts_with("org/apache/logging/") {
        "log4j"
    } else if class.starts_with("com/google/gson/") {
        "gson"
    } else {
        "other"
    }
}

fn is_jdk_or_known(class: &str) -> bool {
    const PREFIXES: [&str; 14] = [
        "java/",
        "javax/",
        "jdk/",
        "sun/",
        "com/sun/",
        "org/w3c/",
        "org/xml/",
        "org/ietf/",
        "org/apache/logging/",
        "com/google/gson/",
        "com/google/common/",
        "org/slf4j/",
        "org/jetbrains/annotations/",
        "kotlin/",
    ];
    PREFIXES.iter().any(|p| class.starts_with(p))
}

/// The game object a generic signature names, as a registry-like name.
fn generic_game_kind(signature: &str) -> Option<GameKind> {
    // `L...DeferredRegister<Lnet/minecraft/world/level/block/Block;>;`
    let start = signature.find("Lnet/minecraft/")?;
    let rest = &signature[start + 1..];
    let end = rest.find(';')?;
    game_kind(&rest[..end])
}

fn method_facts(
    m: &Method,
    cp: &ConstantPool,
    bootstrap: &[BootstrapMethod],
    class: &str,
) -> MethodFacts {
    let mut facts = MethodFacts {
        name: m.name.clone(),
        descriptor: m.descriptor.clone(),
        access: m.access,
        annotations: m.annotations.iter().map(AnnotationFacts::from).collect(),
        has_code: m.code.is_some(),
        ..MethodFacts::default()
    };
    let Some(code) = &m.code else {
        return facts;
    };
    facts.instructions = code.instructions.len();
    facts.handlers = code
        .handlers
        .iter()
        .filter_map(|h| h.catch_type.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    facts.line = code.line_numbers.iter().map(|(_, l)| *l).min();
    // Calls, with the types and constants of their arguments.
    for inv in stackty::simulate(code, cp, class, &m.descriptor, m.access & 0x0008 != 0) {
        let line = code.line_of(inv.offset);
        if inv.kind == InvokeKind::Dynamic {
            let Some(Cp::InvokeDynamic { bsm, nat }) = cp.get(inv.index) else {
                continue;
            };
            let (name, desc) = cp.name_and_type(*nat).unwrap_or(("", ""));
            let bm = bootstrap.get(*bsm as usize);
            let (boot_owner, boot_name) = bm
                .and_then(|b| cp.method_handle(b.method_ref))
                .map(|(o, n, _)| (o.to_owned(), n.to_owned()))
                .unwrap_or_default();
            // LambdaMetafactory's second argument is the implementation.
            let impl_handle = bm.and_then(|b| {
                b.arguments
                    .iter()
                    .filter_map(|a| cp.method_handle(*a))
                    .next()
            });
            facts.indy.push(IndySite {
                name: name.to_owned(),
                descriptor: desc.to_owned(),
                bootstrap_owner: boot_owner,
                bootstrap_name: boot_name,
                impl_owner: impl_handle.map(|(o, _, _)| o.to_owned()),
                impl_name: impl_handle.map(|(_, n, _)| n.to_owned()),
                impl_descriptor: impl_handle.map(|(_, _, d)| d.to_owned()),
                // LambdaMetafactory's third argument is the descriptor of
                // the functional interface method.
                sam_descriptor: bm
                    .and_then(|b| b.arguments.get(2))
                    .and_then(|a| cp.method_type(*a))
                    .map(str::to_owned),
                offset: inv.offset,
                args: inv.args,
                line,
            });
            continue;
        }
        let kind = match inv.kind {
            InvokeKind::Virtual => CallKind::Virtual,
            InvokeKind::Special => CallKind::Special,
            InvokeKind::Static => CallKind::Static,
            _ => CallKind::Interface,
        };
        facts.calls.push(CallRef {
            owner: inv.owner,
            name: inv.name,
            descriptor: inv.descriptor,
            kind,
            offset: inv.offset,
            receiver: inv.receiver,
            args: inv.args,
            line,
        });
    }
    for insn in &code.instructions {
        let line = code.line_of(insn.offset);
        match insn.opcode {
            0xb2..=0xb5 => {
                let Some(index) = insn.cp_index() else {
                    continue;
                };
                let Some((owner, name, desc)) = cp.member_ref(index) else {
                    continue;
                };
                let kind = match insn.opcode {
                    0xb2 => FieldRefKind::GetStatic,
                    0xb3 => FieldRefKind::PutStatic,
                    0xb4 => FieldRefKind::GetField,
                    _ => FieldRefKind::PutField,
                };
                let site = (insn.offset, format!("{owner}.{name}"));
                match kind {
                    FieldRefKind::GetStatic => facts.static_loads.push(site),
                    FieldRefKind::PutStatic => facts.static_stores.push(site),
                    _ => {}
                }
                facts.field_refs.push(FieldRef {
                    owner: owner.to_owned(),
                    name: name.to_owned(),
                    descriptor: desc.to_owned(),
                    kind,
                    offset: insn.offset,
                    line,
                });
            }
            0xbb | 0xbd | 0xc0 | 0xc1 | 0xc5 => {
                if let Some(c) = insn.cp_index().and_then(|i| cp.class_name(i)) {
                    if insn.opcode == 0xbb {
                        facts.new_sites.push((insn.offset, c.to_owned()));
                    }
                    facts.type_refs.push(c.to_owned());
                }
            }
            0x12 | 0x13 | 0x14 => {
                if let Some(text) = insn.cp_index().and_then(|i| cp.string_value(i)) {
                    facts.string_sites.push((insn.offset, text.to_owned()));
                }
            }
            0x99..=0xa8 | 0xc6 | 0xc7 | 0xc8 | 0xc9 | 0xaa | 0xab => facts.branches += 1,
            _ => {}
        }
    }
    facts
}

/// What a class references outside itself: owners of calls and field reads,
/// types it names, its superclass and interfaces.
fn referenced_classes(class: &ClassFile, methods: &[MethodFacts]) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = class.referenced_classes().into_iter().collect();
    if let Some(s) = &class.super_name {
        out.insert(s.clone());
    }
    out.extend(class.interfaces.iter().cloned());
    for f in &class.fields {
        out.extend(MethodFacts::class_of_type(&f.descriptor).map(str::to_owned));
    }
    for m in methods {
        // A type used only in a signature has no class entry in the constant
        // pool, so the descriptors are read as well.
        out.extend(m.signature_classes());
        for c in &m.calls {
            out.insert(c.owner.clone());
            let (params, ret) = parse_method_descriptor(&c.descriptor);
            out.extend(
                params
                    .iter()
                    .chain(std::iter::once(&ret))
                    .filter_map(|t| MethodFacts::class_of_type(t).map(str::to_owned)),
            );
        }
        for f in &m.field_refs {
            out.insert(f.owner.clone());
            out.extend(MethodFacts::class_of_type(&f.descriptor).map(str::to_owned));
        }
        for t in &m.type_refs {
            out.insert(t.clone());
        }
        for s in &m.indy {
            if let Some(o) = &s.impl_owner {
                out.insert(o.clone());
            }
            if let Some(d) = &s.impl_descriptor {
                let (params, ret) = parse_method_descriptor(d);
                out.extend(
                    params
                        .iter()
                        .chain(std::iter::once(&ret))
                        .filter_map(|t| MethodFacts::class_of_type(t).map(str::to_owned)),
                );
            }
        }
    }
    out.remove(&class.name);
    out
}

fn side_of_refs(refs: &BTreeSet<String>) -> Side {
    let client = refs.iter().any(|r| r.starts_with("net/minecraft/client/"));
    let server = refs.iter().any(|r| {
        r.starts_with("net/minecraft/server/")
            || r.starts_with("net/minecraft/world/level/storage/")
            || r.starts_with("net/minecraft/server")
    });
    match (client, server) {
        (true, true) => Side::Both,
        (true, false) => Side::Client,
        (false, true) => Side::Server,
        (false, false) => Side::Both,
    }
}

const ENTRYPOINT_INTERFACES: [(&str, &str, Side); 8] = [
    ("net/fabricmc/api/ModInitializer", "main", Side::Both),
    ("net/fabricmc/api/ClientModInitializer", "client", Side::Client),
    (
        "net/fabricmc/api/DedicatedServerModInitializer",
        "server",
        Side::Server,
    ),
    ("org/quiltmc/loader/api/ModInitializer", "init", Side::Both),
    (
        "org/quiltmc/loader/api/ClientModInitializer",
        "client_init",
        Side::Client,
    ),
    (
        "org/quiltmc/loader/api/DedicatedServerModInitializer",
        "server_init",
        Side::Server,
    ),
    ("net/minecraftforge/fml/ModContainer", "mod", Side::Both),
    ("net/neoforged/fml/ModContainer", "mod", Side::Both),
];

fn analyze_class(
    file: &ClassFile,
    own: &BTreeSet<String>,
    deps: &BTreeMap<String, ClassFile>,
    uncertainties: &mut Vec<Uncertainty>,
) -> ClassFacts {
    let methods: Vec<MethodFacts> = file
        .methods
        .iter()
        .map(|m| method_facts(m, &file.cp, &file.bootstrap_methods, &file.name))
        .collect();
    let refs = referenced_classes(file, &methods);
    let mut facts = ClassFacts {
        name: file.name.clone(),
        super_name: file.super_name.clone(),
        interfaces: file.interfaces.clone(),
        access: file.access,
        java_major: file.major,
        annotations: file.annotations.iter().map(AnnotationFacts::from).collect(),
        fields: file
            .fields
            .iter()
            .map(|f| FieldFacts {
                name: f.name.clone(),
                descriptor: f.descriptor.clone(),
                access: f.access,
                signature: f.signature.clone(),
                annotations: f.annotations.iter().map(AnnotationFacts::from).collect(),
            })
            .collect(),
        side: side_of_refs(&refs),
        source_file: file.source_file.clone(),
        outer: file
            .inner_classes
            .iter()
            .find(|i| i.inner == file.name)
            .and_then(|i| i.outer.clone()),
        ..ClassFacts::default()
    };
    // The first class of the superclass chain the mod does not contain.
    let mut cursor = file.super_name.clone();
    let mut guard = 0;
    while let Some(name) = cursor {
        if !own.contains(&name) {
            facts.external_super = Some(name.clone());
            facts.game_kind = game_kind(&name);
            break;
        }
        guard += 1;
        if guard > 64 {
            break;
        }
        cursor = deps.get(&name).and_then(|c| c.super_name.clone());
    }
    for i in &file.interfaces {
        if let Some(kind) = game_kind(i) {
            if kind != GameKind::Other {
                facts.game_interfaces.push(i.clone());
            }
        }
    }
    for (interface, entry, side) in ENTRYPOINT_INTERFACES {
        if file.interfaces.iter().any(|i| i == interface) {
            facts.entrypoints.push(entry.to_owned());
            facts.side = facts.side.merge(side);
            break;
        }
    }
    // `@Mod("id")` marks the mod class of a Forge or NeoForge mod.
    for annotation in &facts.annotations {
        if MOD_ANNOTATIONS.contains(&annotation.type_name.as_str()) {
            facts.mod_id = annotation.get("value").first().cloned();
            if !facts.entrypoints.iter().any(|e| e == "mod") {
                facts.entrypoints.push("mod".to_owned());
            }
        }
    }
    facts.methods = methods;
    facts.overrides = find_overrides(&facts, deps, uncertainties);
    facts
}

/// Whether a method can replace an inherited one: not a constructor, not
/// static, not private, not synthetic, not final.
fn can_override(m: &MethodFacts) -> bool {
    const ACC_PRIVATE: u16 = 0x0002;
    const ACC_STATIC: u16 = 0x0008;
    const ACC_FINAL: u16 = 0x0010;
    const ACC_SYNTHETIC: u16 = 0x1000;
    m.access & (ACC_PRIVATE | ACC_STATIC | ACC_FINAL | ACC_SYNTHETIC) == 0
        && m.name != "<init>"
        && m.name != "<clinit>"
        && m.has_code
}

/// The methods of `class` and of its superclasses that are in `deps`.
fn chain<'a>(deps: &'a BTreeMap<String, ClassFile>, class: &str) -> Vec<&'a ClassFile> {
    let mut out = Vec::new();
    let mut cursor = Some(class.to_owned());
    let mut seen = BTreeSet::new();
    while let Some(name) = cursor {
        if !seen.insert(name.clone()) {
            break;
        }
        let Some(file) = deps.get(&name) else {
            break;
        };
        out.push(file);
        cursor = file.super_name.clone();
    }
    out
}

/// Finds the methods of a class that replace methods of a game class.
///
/// When the game class is in the dependency jars the match is by name and
/// descriptor and is certain. When it is not, every method that could replace
/// an inherited one is taken as an override and the class is marked as
/// uncertain, so a person can check it.
fn find_overrides(
    facts: &ClassFacts,
    deps: &BTreeMap<String, ClassFile>,
    uncertainties: &mut Vec<Uncertainty>,
) -> Vec<Override> {
    let mut out = Vec::new();
    let Some(super_name) = facts.external_super.as_deref() else {
        return out;
    };
    // Only game classes and game interfaces are replaced.
    let extends_game = facts.game_kind.is_some_and(|k| k != GameKind::Other);
    let game_interfaces: Vec<&String> = facts
        .game_interfaces
        .iter()
        .collect();
    if !extends_game && game_interfaces.is_empty() {
        return out;
    }
    let super_chain = chain(deps, super_name);
    let interface_files: Vec<&ClassFile> = game_interfaces
        .iter()
        .filter_map(|i| deps.get(i.as_str()))
        .collect();
    let mut assumed = false;
    for m in facts.methods.iter().filter(|m| can_override(m)) {
        let mut found = None;
        for file in &super_chain {
            if file
                .methods
                .iter()
                .any(|x| x.name == m.name && x.descriptor == m.descriptor)
            {
                found = Some(file.name.clone());
                break;
            }
        }
        if found.is_none() {
            // An interface method may be implemented with narrower parameter
            // types than the interface declares, so a generic override has a
            // different descriptor. Match on the name and parameter count.
            let arity = parse_method_descriptor(&m.descriptor).0.len();
            for file in &interface_files {
                if file
                    .methods
                    .iter()
                    .any(|x| x.name == m.name && parse_method_descriptor(&x.descriptor).0.len() == arity)
                {
                    found = Some(file.name.clone());
                    break;
                }
            }
        }
        match found {
            Some(inherited_from) => out.push(Override {
                name: m.name.clone(),
                descriptor: m.descriptor.clone(),
                inherited_from: Some(inherited_from),
                confidence: Confidence::High,
            }),
            None if super_chain.is_empty() && interface_files.is_empty() => {
                assumed = true;
                out.push(Override {
                    name: m.name.clone(),
                    descriptor: m.descriptor.clone(),
                    inherited_from: None,
                    confidence: Confidence::Medium,
                });
            }
            None => {}
        }
    }
    if assumed {
        uncertainties.push(Uncertainty {
            kind: "super_class_unavailable".to_owned(),
            subject: facts.name.clone(),
            message: format!(
                "{} extends {} but that class was not given to the analyzer; its methods that could replace inherited ones are taken as overrides",
                facts.name, super_name
            ),
        });
    }
    out
}

/// Runs every rule over the mod's classes.
///
/// `deps` are class files from the mod's dependency jars. They are not
/// analyzed; they let the rules read what the mod's own bytecode does not
/// carry, such as the generic type of a Fabric `Event<T>` field.
pub fn analyze(classes: &[Input<'_>], deps: &[Input<'_>]) -> Analysis {
    let mut parsed: Vec<(String, Result<ClassFile, String>)> = Vec::new();
    for input in classes {
        let result = ClassFile::parse(input.bytes)
            .map_err(|e| e.to_string())
            .map(|mut c| {
                // A jar may hold a class under a path that is not its name.
                c.name = c.name.clone();
                c
            });
        parsed.push((input.name.to_owned(), result));
    }
    let mut dep_index: BTreeMap<String, ClassFile> = BTreeMap::new();
    for input in deps {
        if let Ok(c) = ClassFile::parse(input.bytes) {
            dep_index.insert(c.name.clone(), c);
        }
    }
    let own: BTreeSet<String> = parsed
        .iter()
        .filter_map(|(_, r)| r.as_ref().ok().map(|c| c.name.clone()))
        .collect();
    let mut analysis = Analysis {
        dependency_classes: dep_index.len(),
        ..Analysis::default()
    };
    for (entry, result) in &parsed {
        match result {
            Ok(file) => {
                let facts = analyze_class(file, &own, &dep_index, &mut analysis.uncertainties);
                analysis.index.insert(facts.name.clone(), analysis.classes.len());
                analysis.classes.push(facts);
            }
            Err(message) => {
                analysis.uncertainties.push(Uncertainty {
                    kind: "unparsable_class".to_owned(),
                    subject: entry.clone(),
                    message: format!("class file could not be parsed: {message}"),
                });
                analysis.classes.push(ClassFacts {
                    name: entry.trim_end_matches(".class").to_owned(),
                    parse_error: Some(message.clone()),
                    ..ClassFacts::default()
                });
            }
        }
    }
    let class_files: BTreeMap<String, &ClassFile> = parsed
        .iter()
        .filter_map(|(_, r)| r.as_ref().ok().map(|c| (c.name.clone(), c)))
        .collect();

    // Per class: dependencies, API usage, side.
    for facts in &analysis.classes {
        let Some(file) = class_files.get(&facts.name) else {
            continue;
        };
        let refs = referenced_classes(file, &facts.methods);
        analysis
            .class_dependencies
            .insert(facts.name.clone(), refs.clone());
        for r in &refs {
            if own.contains(r) {
                continue;
            }
            let root = api_root(r);
            let usage = analysis.api_usage.entry(root.to_owned()).or_default();
            usage.classes.insert(r.clone());
            usage.side = usage.side.merge(facts.side);
            if !own.contains(r) && !dep_index.contains_key(r) && !is_jdk_or_known(r) {
                analysis.unresolved_classes.insert(r.clone());
            }
        }
        for m in &facts.methods {
            for c in &m.calls {
                if own.contains(&c.owner) {
                    continue;
                }
                let usage = analysis.api_usage.entry(api_root(&c.owner).to_owned()).or_default();
                usage
                    .members
                    .insert(format!("{}.{}{}", c.owner, c.name, c.descriptor));
            }
            for f in &m.field_refs {
                if own.contains(&f.owner) {
                    continue;
                }
                let usage = analysis.api_usage.entry(api_root(&f.owner).to_owned()).or_default();
                usage
                    .members
                    .insert(format!("{}.{}:{}", f.owner, f.name, f.descriptor));
            }
        }
    }

    // Calls between the mod's own methods.
    for facts in &analysis.classes {
        for m in &facts.methods {
            for c in &m.calls {
                if own.contains(&c.owner) {
                    analysis.call_graph.push(CallEdge {
                        from_class: facts.name.clone(),
                        from_method: m.id(),
                        to_class: c.owner.clone(),
                        to_method: format!("{}{}", c.name, c.descriptor),
                        dynamic: false,
                    });
                }
            }
            for s in &m.indy {
                if let (Some(o), Some(n), Some(d)) = (&s.impl_owner, &s.impl_name, &s.impl_descriptor) {
                    if own.contains(o) {
                        analysis.call_graph.push(CallEdge {
                            from_class: facts.name.clone(),
                            from_method: m.id(),
                            to_class: o.clone(),
                            to_method: format!("{n}{d}"),
                            dynamic: true,
                        });
                    }
                }
            }
        }
    }
    analysis.call_graph.sort();
    analysis.call_graph.dedup();

    // Events, registrations, mixins and API categories, per method.
    let classes_snapshot = analysis.classes.clone();
    for facts in &classes_snapshot {
        detect_mixin(facts, &mut analysis);
        for m in &facts.methods {
            detect_events(facts, m, &own, &dep_index, &mut analysis);
            detect_registrations(facts, m, &classes_snapshot, &mut analysis);
            detect_api_uses(facts, m, &mut analysis);
        }
    }
    link_registration_values(&classes_snapshot, &mut analysis);
    resolve_listeners(&classes_snapshot, &mut analysis);
    analysis.events.sort_by(|a, b| {
        (&a.event, &a.class, &a.method).cmp(&(&b.event, &b.class, &b.method))
    });
    analysis.events.dedup_by(|a, b| {
        a.event == b.event && a.class == b.class && a.method == b.method && a.mechanism == b.mechanism
    });
    analysis.registrations.sort_by(|a, b| {
        (&a.class, &a.method, &a.kind).cmp(&(&b.class, &b.method, &b.kind))
    });
    analysis.side = analysis
        .classes
        .iter()
        .fold(Side::Unknown, |acc, c| acc.merge(c.side));
    analysis
}

fn detect_mixin(facts: &ClassFacts, analysis: &mut Analysis) {
    let Some(annotation) = facts
        .annotations
        .iter()
        .find(|a| a.type_name == MIXIN_ANNOTATION)
    else {
        return;
    };
    let mut targets = annotation.classes("value");
    targets.extend(annotation.get("targets").iter().cloned());
    let mut handlers = Vec::new();
    let mut shadows = facts
        .fields
        .iter()
        .flat_map(|f| f.annotations.iter())
        .filter(|a| {
            matches!(
                simple_name(&a.type_name),
                "Shadow" | "Accessor" | "Invoker" | "Final" | "Mutable"
            )
        })
        .count();
    for m in &facts.methods {
        for a in &m.annotations {
            let kind = simple_name(&a.type_name);
            if MIXIN_INJECTORS.contains(&kind) {
                handlers.push(MixinHandler {
                    kind: kind.to_owned(),
                    method: m.name.clone(),
                    descriptor: m.descriptor.clone(),
                    target_methods: a.get("method").to_vec(),
                    at: a.get("at").to_vec(),
                    // A boolean element is the constant 1 or 0.
                    cancellable: a
                        .get("cancellable")
                        .iter()
                        .any(|v| v == "1" || v == "true"),
                    line: m.line,
                });
            } else if kind == "Shadow" || kind == "Accessor" || kind == "Invoker" {
                shadows += 1;
            }
        }
    }
    analysis.mixins.push(MixinInfo {
        class: facts.name.clone(),
        targets,
        handlers,
        shadows,
    });
}

fn detect_events(
    facts: &ClassFacts,
    m: &MethodFacts,
    own: &BTreeSet<String>,
    deps: &BTreeMap<String, ClassFile>,
    analysis: &mut Analysis,
) {
    let mutates = m.calls.iter().any(|c| {
        matches!(
            c.name.as_str(),
            "cancel" | "setCanceled" | "setResult" | "setReturnValue" | "setAccepted"
        )
    });
    // 1. `@SubscribeEvent` methods.
    if SUBSCRIBE_EVENTS.iter().any(|a| m.has_annotation(a)) {
        if let Some(event) = m.parameter_types().first().cloned() {
            analysis.events.push(EventSubscription {
                event,
                mechanism: EventMechanism::SubscribeEvent,
                class: facts.name.clone(),
                method: m.name.clone(),
                descriptor: m.descriptor.clone(),
                listener: None,
                mutates_outcome: mutates,
                line: m.line,
                confidence: Confidence::High,
                evidence: format!(
                    "method {}{} is annotated @SubscribeEvent and takes the event as its first parameter",
                    m.name, m.descriptor
                ),
            });
        } else {
            analysis.uncertainties.push(Uncertainty {
                kind: "event_without_parameter".to_owned(),
                subject: format!("{}.{}", facts.name, m.name),
                message: "@SubscribeEvent method takes no parameter: the event is unknown".to_owned(),
            });
        }
    }
    // The dynamic call site that produced the argument of each call is the
    // last one before it, so the sites and the calls are walked together in
    // code order.
    let mut next_indy = 0usize;
    for call in &m.calls {
        while next_indy < m.indy.len() && m.indy[next_indy].offset < call.offset {
            next_indy += 1;
        }
        let site = if next_indy == 0 {
            None
        } else {
            Some(&m.indy[next_indy - 1])
        };
        // Each rule below uses it once; the rules are alternatives.
        let listener = site.and_then(listener_of);
        // 2. `EVENT_BUS.addListener(listener)`.
        if call.name == "addListener"
            && simple_name(&call.owner) == "IEventBus"
            && call.descriptor.starts_with("(Ljava/util/function/Consumer;")
        {
            // The listener is a `Consumer<Event>`: the event is the first
            // parameter of the functional interface method.
            let event = site
                .and_then(|s| s.sam_first_param().or_else(|| s.impl_first_param()));
            match event {
                Some(event) => {
                    let evidence = format!(
                        "{}.addListener with {}",
                        call.owner,
                        listener.as_deref().unwrap_or("a listener")
                    );
                    analysis.events.push(EventSubscription {
                        event,
                        mechanism: EventMechanism::BusListener,
                        class: facts.name.clone(),
                        method: m.name.clone(),
                        descriptor: m.descriptor.clone(),
                        listener: listener.clone(),
                        mutates_outcome: mutates,
                        line: call.line,
                        confidence: Confidence::High,
                        evidence,
                    })
                }
                None => analysis.uncertainties.push(Uncertainty {
                    kind: "listener_without_target".to_owned(),
                    subject: format!("{}.{}", facts.name, m.name),
                    message: "addListener(Consumer) call whose listener could not be resolved"
                        .to_owned(),
                }),
            }
        }
        // 3. Fabric and Quilt `Event<T>.register(listener)`.
        if call.name == "register"
            && call.descriptor == "(Ljava/lang/Object;)V"
            && (call.owner == FABRIC_EVENT
                || call.owner == QUILT_EVENT
                || (simple_name(&call.owner) == "Event"
                    && (call.owner.starts_with("net/fabricmc/")
                        || call.owner.starts_with("org/quiltmc/"))))
        {
            let mechanism = if call.owner.starts_with("org/quiltmc/") {
                EventMechanism::QuiltEvent
            } else {
                EventMechanism::FabricEvent
            };
            // The listener interface is the event type. It is the type of
            // the argument when the listener is a lambda or a method
            // reference passed straight to `register`.
            let argument = call
                .args
                .first()
                .and_then(StackValue::class_name)
                .filter(|t| !t.starts_with("java/"))
                .map(str::to_owned)
                .or_else(|| site.and_then(IndySite::sam_type));
            let (event, confidence, evidence) = match argument {
                Some(event) => (
                    event.clone(),
                    Confidence::High,
                    format!("{}.register with a listener of type {event}", call.owner),
                ),
                None => {
                    // The field's generic type is in the API's class file,
                    // not in the mod's.
                    let field = call.receiver.as_ref().and_then(StackValue::static_field);
                    let from_signature = field.and_then(|field| {
                        let (owner, name) = field.rsplit_once('.')?;
                        let class = deps.get(owner)?;
                        let field = class.fields.iter().find(|x| x.name == name)?;
                        let sig = field.signature.as_deref()?;
                        let start = sig.find("Lnet/")?;
                        let rest = &sig[start + 1..];
                        let end = rest.find(';')?;
                        Some(rest[..end].to_owned())
                    });
                    match (from_signature, field) {
                        (Some(event), Some(field)) => (
                            event.clone(),
                            Confidence::Medium,
                            format!(
                                "{field} is Event<{event}> by its signature in the dependency"
                            ),
                        ),
                        (None, Some(field)) => {
                            analysis.uncertainties.push(Uncertainty {
                                kind: "event_generic_unresolved".to_owned(),
                                subject: field.to_owned(),
                                message: format!(
                                    "{field} is an Event<T> whose type argument is not in the mod's bytecode; give the dependency jar to resolve it"
                                ),
                            });
                            (
                                field.to_owned(),
                                Confidence::Low,
                                format!("{field} is an Event<T>; its type argument is unknown"),
                            )
                        }
                        _ => (
                            call.owner.clone(),
                            Confidence::Low,
                            "Event.register call on a value that is not a field".to_owned(),
                        ),
                    }
                }
            };
            analysis.events.push(EventSubscription {
                event,
                mechanism,
                class: facts.name.clone(),
                method: m.name.clone(),
                descriptor: m.descriptor.clone(),
                listener: listener.clone(),
                mutates_outcome: mutates,
                line: call.line,
                confidence,
                evidence,
            });
        }
        // 4. A callback interface's static `register(listener)`.
        if call.name == "register"
            && call.kind == CallKind::Static
            && call.descriptor.ends_with(";)V")
            && call.descriptor.starts_with("(L")
        {
            if let Some(listener_type) = class_of_descriptor(
                call.descriptor
                    .trim_start_matches('(')
                    .trim_end_matches(")V"),
            ) {
                let api = api_root(listener_type);
                if matches!(api, "fabric" | "quilt" | "forge" | "neoforge") {
                    let evidence = format!(
                        "{}.register takes a {listener_type} listener",
                        call.owner
                    );
                    analysis.events.push(EventSubscription {
                        event: listener_type.to_owned(),
                        mechanism: EventMechanism::StaticRegister,
                        class: facts.name.clone(),
                        method: m.name.clone(),
                        descriptor: m.descriptor.clone(),
                        listener: listener.clone(),
                        mutates_outcome: mutates,
                        line: call.line,
                        confidence: Confidence::High,
                        evidence,
                    });
                }
            }
        }
    }
    let _ = own;
}

/// The method a dynamic call site points at, as `class.name(descriptor)`.
fn listener_of(site: &IndySite) -> Option<String> {
    Some(format!(
        "{}.{}{}",
        site.impl_owner.as_deref()?,
        site.impl_name.as_deref()?,
        site.impl_descriptor.as_deref()?
    ))
}


/// The registry's field name, when the argument is a field of the game's
/// `Registries` class (`Registries.BLOCK`).
fn registry_argument(value: Option<&StackValue>) -> Option<String> {
    let field = value?.static_field()?;
    let (owner, name) = field.rsplit_once('.')?;
    owner.ends_with("/Registries").then(|| name.to_owned())
}

/// The id built just before `offset`, read from the `Identifier` (or the
/// older `ResourceLocation`) the method constructed for it.
fn identifier_before(m: &MethodFacts, offset: u32) -> Option<String> {
    let call = m.calls.iter().rev().find(|c| {
        c.offset < offset
            && matches!(simple_name(&c.owner), "Identifier" | "ResourceLocation")
            && (c.name == "<init>"
                || matches!(
                    c.name.as_str(),
                    "of" | "fromNamespaceAndPath" | "tryBuild" | "parse"
                ))
    })?;
    let strings: Vec<&str> = call.args.iter().filter_map(StackValue::as_str).collect();
    match strings.as_slice() {
        [one] if one.contains(':') => Some((*one).to_owned()),
        [namespace, path] => Some(format!("{namespace}:{path}")),
        _ => None,
    }
}

fn detect_registrations(
    facts: &ClassFacts,
    m: &MethodFacts,
    classes: &[ClassFacts],
    analysis: &mut Analysis,
) {
    for call in &m.calls {
        // `Registry.register(Registries.BLOCK, id, value)`.
        if call.kind == CallKind::Static
            && call.owner == "net/minecraft/core/Registry"
            && call.name == "register"
        {
            let registry = registry_argument(call.args.first());
            let id = identifier_before(m, call.offset);
            let value = call.args.get(2);
            // A value read from a static field is resolved later, from what
            // the field was initialised with.
            let value_field = value.and_then(StackValue::static_field).map(str::to_owned);
            let value_class = match value {
                Some(StackValue::StaticField { .. }) | None => None,
                Some(other) => other.class_name().map(str::to_owned),
            };
            let confidence = if id.is_some() && (value_class.is_some() || value_field.is_some()) {
                Confidence::High
            } else {
                Confidence::Medium
            };
            analysis.registrations.push(Registration {
                kind: RegistrationKind::RegistryRegister,
                registry,
                value_field,
                id,
                value_class,
                class: facts.name.clone(),
                method: m.name.clone(),
                offset: call.offset,
                line: call.line,
                confidence,
                evidence: "Registry.register(Registries.*, Identifier, value)".to_owned(),
            });
        }
        // `DeferredRegister.create(registry, modid)`.
        if call.kind == CallKind::Static
            && simple_name(&call.owner) == "DeferredRegister"
            && call.name == "create"
        {
            analysis.registrations.push(Registration {
                kind: RegistrationKind::DeferredRegister,
                registry: registry_argument(call.args.first()),
                value_field: None,
                id: call.args.get(1).and_then(StackValue::as_str).map(str::to_owned),
                value_class: None,
                class: facts.name.clone(),
                method: m.name.clone(),
                offset: call.offset,
                line: call.line,
                confidence: Confidence::High,
                evidence: format!("{}.create(registry, modid)", call.owner),
            });
        }
        // `deferredRegister.register("name", supplier)`.
        if call.name == "register"
            && simple_name(&call.owner) == "DeferredRegister"
            && call.descriptor.starts_with("(Ljava/lang/String;")
        {
            // The registry is the generic argument of the mod's field the
            // register was read from.
            let registry = call
                .receiver
                .as_ref()
                .and_then(StackValue::static_field)
                .and_then(|field| {
                    let (owner, name) = field.rsplit_once('.')?;
                    (owner == facts.name).then_some(name)
                })
                .and_then(|name| facts.field(name))
                .and_then(|f| f.signature.as_deref())
                .and_then(generic_game_kind)
                .map(|k| registry_field(k).unwrap_or(k.as_str()).to_owned());
            analysis.registrations.push(Registration {
                kind: RegistrationKind::DeferredRegisterEntry,
                registry,
                value_field: None,
                id: call.args.first().and_then(StackValue::as_str).map(str::to_owned),
                value_class: None,
                class: facts.name.clone(),
                method: m.name.clone(),
                offset: call.offset,
                line: call.line,
                confidence: Confidence::High,
                evidence: format!("{}.register(name, supplier)", call.owner),
            });
        }
    }
    // `new` of a class that extends a game class. A cast to one is not a
    // registration, so only the `new` instructions count.
    for (_, t) in &m.new_sites {
        let Some(target) = classes.iter().find(|c| &c.name == t) else {
            continue;
        };
        if let Some(kind) = target.game_kind {
            if kind != GameKind::Other && kind != GameKind::Unread {
                analysis.registrations.push(Registration {
                    kind: RegistrationKind::GameObject,
                    registry: Some(kind.as_str().to_owned()),
                    value_field: None,
                    id: None,
                    value_class: Some(t.clone()),
                    class: facts.name.clone(),
                    method: m.name.clone(),
                    offset: 0,
                    line: m.line,
                    confidence: Confidence::High,
                    evidence: format!(
                        "new {} (extends {})",
                        t,
                        target.external_super.clone().unwrap_or_default()
                    ),
                });
            }
        }
    }
}

/// Looks at the body of each listener that was passed as a method reference
/// or a lambda, to see whether it cancels the event or replaces its result.
fn resolve_listeners(classes: &[ClassFacts], analysis: &mut Analysis) {
    const OUTCOME_CALLS: [&str; 5] = [
        "cancel",
        "setCanceled",
        "setResult",
        "setReturnValue",
        "setAccepted",
    ];
    for event in &mut analysis.events {
        let Some(listener) = event.listener.clone() else {
            continue;
        };
        // `class.name(descriptor)`
        let Some((class, rest)) = listener.split_once('.') else {
            continue;
        };
        let Some(open) = rest.find('(') else {
            continue;
        };
        let name = &rest[..open];
        let descriptor = &rest[open..];
        let Some(target) = classes.iter().find(|c| c.name == class) else {
            continue;
        };
        let Some(method) = target
            .methods
            .iter()
            .find(|m| m.name == name && m.descriptor == descriptor)
        else {
            continue;
        };
        if method
            .calls
            .iter()
            .any(|c| OUTCOME_CALLS.contains(&c.name.as_str()))
        {
            event.mutates_outcome = true;
        }
    }
}

/// Refines the class each registration registers.
///
/// The argument of `register` is typed as the game class, so a subclass held
/// in a static field is not visible at the call. This traces one step back:
/// the mod's static field that was read before the call, or the body of the
/// supplier lambda.
fn link_registration_values(classes: &[ClassFacts], analysis: &mut Analysis) {
    // `owner.field` -> the class instantiated and stored there in `<clinit>`.
    let mut field_values: BTreeMap<String, String> = BTreeMap::new();
    for c in classes {
        let Some(clinit) = c.method("<clinit>", "()V") else {
            continue;
        };
        for (offset, field) in &clinit.static_stores {
            // `field` is already `owner.name`. The value may be a class of
            // the game: a vanilla block registered under a new id.
            if let Some(value) = clinit.constructed_before(*offset) {
                field_values.insert(field.clone(), value.to_owned());
            }
        }
    }
    let by_name: BTreeMap<&str, &ClassFacts> =
        classes.iter().map(|c| (c.name.as_str(), c)).collect();
    for reg in &mut analysis.registrations {
        let Some(class) = by_name.get(reg.class.as_str()) else {
            continue;
        };
        let Some(method) = class.methods.iter().find(|m| m.name == reg.method) else {
            continue;
        };
        let offset = reg.offset;
        match reg.kind {
            RegistrationKind::RegistryRegister => {
                // The value was read from a static field of the mod.
                let Some(field) = reg.value_field.clone() else {
                    continue;
                };
                if let Some(value) = field_values.get(&field) {
                    reg.value_class = Some(value.clone());
                    reg.evidence.push_str(&format!(
                        "; registers {field}, initialised with new {value}"
                    ));
                }
            }
            RegistrationKind::DeferredRegisterEntry => {
                if reg.value_class.is_some() {
                    continue;
                }
                // The supplier: a lambda or a constructor reference made
                // just before the call.
                let site = method.indy.iter().rev().find(|s| {
                    s.offset < offset
                        && s.produced_type().as_deref() == Some("java/util/function/Supplier")
                });
                let Some(site) = site else { continue };
                let (Some(owner), Some(name), Some(descriptor)) =
                    (&site.impl_owner, &site.impl_name, &site.impl_descriptor)
                else {
                    continue;
                };
                if name == "<init>" {
                    reg.value_class = Some(owner.clone());
                    reg.evidence
                        .push_str(&format!("; supplier is {owner}::new"));
                    continue;
                }
                let method_id = format!("{name}{descriptor}");
                let Some(target) = by_name.get(owner.as_str()) else {
                    continue;
                };
                // The supplier returns the object it constructs last.
                let value = target
                    .methods
                    .iter()
                    .find(|m| m.id() == method_id)
                    .and_then(|m| m.constructed_before(u32::MAX))
                    .map(str::to_owned);
                if let Some(value) = value {
                    reg.value_class = Some(value.clone());
                    reg.evidence
                        .push_str(&format!("; supplier {owner}.{name} returns new {value}"));
                }
            }
            _ => {}
        }
    }
}

/// API classes by category. A class matches when its name starts with one of
/// the prefixes.
const API_CATEGORIES: &[(&str, &str, &[&str])] = &[
    (
        "networking",
        "payload",
        &[
            "net/minecraft/network/packet/CustomPayload",
            "net/minecraft/network/packet/Packet",
            "net/minecraft/network/RegistryByteBuf",
            "net/minecraft/network/codec/",
            "net/fabricmc/fabric/api/networking/",
            "net/fabricmc/fabric/api/client/networking/",
            "net/neoforged/neoforge/network/",
            "net/minecraftforge/network/",
            "org/quiltmc/qsl/networking/",
        ],
    ),
    (
        "commands",
        "command",
        &[
            "net/minecraft/commands/",
            "net/minecraftforge/event/RegisterCommandsEvent",
            "net/neoforged/neoforge/event/RegisterCommandsEvent",
            "net/fabricmc/fabric/api/command/",
            "net/fabricmc/fabric/api/client/command/",
            "org/quiltmc/qsl/command/",
        ],
    ),
    (
        "capabilities",
        "capability",
        &[
            "net/neoforged/neoforge/capabilities/",
            "net/minecraftforge/capabilities/",
            "net/fabricmc/fabric/api/capability/",
            "net/fabricmc/fabric/api/lookup/",
            "org/quiltmc/qsl/lookup/",
        ],
    ),
    (
        "attachments",
        "attachment",
        &[
            "net/neoforged/neoforge/attachment/",
            "net/fabricmc/fabric/api/attachment/",
            "org/quiltmc/qsl/attachment/",
        ],
    ),
    (
        "config",
        "config",
        &[
            "net/neoforged/neoforge/common/ModConfigSpec",
            "net/neoforged/neoforge/event/ModConfigEvent",
            "net/minecraftforge/common/ForgeConfigSpec",
            "net/minecraftforge/fml/config/",
            "net/minecraftforge/event/ModConfigEvent",
            "net/fabricmc/loader/api/FabricLoader",
            "net/fabricmc/fabric/api/config/",
            "org/quiltmc/loader/api/QuiltLoader",
            "me/shedaniel/autoconfig/",
            "com/terraformersmc/modmenu/",
        ],
    ),
];

const REFLECTION: &[(&str, &str)] = &[
    ("java/lang/Class", "forName"),
    ("java/lang/Class", "getDeclaredMethod"),
    ("java/lang/Class", "getDeclaredField"),
    ("java/lang/Class", "getMethod"),
    ("java/lang/Class", "getField"),
    ("java/lang/Class", "newInstance"),
    ("java/lang/ClassLoader", "loadClass"),
    ("java/lang/reflect/Method", "invoke"),
    ("java/lang/reflect/Constructor", "newInstance"),
    ("java/lang/reflect/Field", "get"),
    ("java/lang/reflect/Field", "set"),
    ("java/lang/reflect/AccessibleObject", "setAccessible"),
    ("java/lang/invoke/MethodHandles", "lookup"),
    ("java/lang/invoke/MethodHandles$Lookup", "findVirtual"),
    ("java/lang/invoke/MethodHandles$Lookup", "findStatic"),
    ("java/lang/invoke/MethodHandles$Lookup", "findConstructor"),
    ("java/lang/invoke/MethodHandle", "invoke"),
    ("sun/misc/Unsafe", "getObject"),
    ("sun/misc/Unsafe", "putObject"),
];

fn push_use(list: &mut Vec<ApiUse>, facts: &ClassFacts, m: &MethodFacts, category: &str, api: &str, line: Option<u16>, detail: String) {
    let use_ = ApiUse {
        category: category.to_owned(),
        api: api.to_owned(),
        class: facts.name.clone(),
        method: m.name.clone(),
        line,
        detail,
    };
    if !list.contains(&use_) {
        list.push(use_);
    }
}

fn detect_api_uses(facts: &ClassFacts, m: &MethodFacts, analysis: &mut Analysis) {
    let mut hits: Vec<(String, String, Option<u16>, String)> = Vec::new();
    for c in &m.calls {
        for (category, _, prefixes) in API_CATEGORIES {
            if prefixes.iter().any(|p| c.owner.starts_with(p)) {
                hits.push((
                    (*category).to_owned(),
                    format!("{}.{}", c.owner, c.name),
                    c.line,
                    format!("calls {}{}", c.name, c.descriptor),
                ));
            }
        }
        if let Some((_, name)) = REFLECTION
            .iter()
            .find(|(owner, n)| *owner == c.owner && *n == c.name)
        {
            hits.push((
                "reflection".to_owned(),
                format!("{}.{}", c.owner, c.name),
                c.line,
                format!("reflective call {}{}", name, c.descriptor),
            ));
        }
    }
    for f in &m.field_refs {
        for (category, _, prefixes) in API_CATEGORIES {
            if prefixes.iter().any(|p| f.owner.starts_with(p)) {
                hits.push((
                    (*category).to_owned(),
                    format!("{}.{}", f.owner, f.name),
                    f.line,
                    format!("reads or writes field of type {}", f.descriptor),
                ));
            }
        }
    }
    for t in &m.type_refs {
        for (category, _, prefixes) in API_CATEGORIES {
            if prefixes.iter().any(|p| t.starts_with(p)) {
                hits.push((
                    (*category).to_owned(),
                    t.clone(),
                    m.line,
                    "instantiates or casts to this type".to_owned(),
                ));
            }
        }
    }
    for s in &m.indy {
        if !s.is_lambda() && !s.is_string_concat() {
            hits.push((
                "dynamic".to_owned(),
                format!("{}.{}", s.bootstrap_owner, s.bootstrap_name),
                s.line,
                format!("invokedynamic {}:{}", s.name, s.descriptor),
            ));
        }
    }
    for (category, api, line, detail) in hits {
        match category.as_str() {
            "networking" => push_use(&mut analysis.networking, facts, m, "networking", &api, line, detail),
            "commands" => push_use(&mut analysis.commands, facts, m, "commands", &api, line, detail),
            "capabilities" => push_use(&mut analysis.capabilities, facts, m, "capabilities", &api, line, detail),
            "attachments" => push_use(&mut analysis.attachments, facts, m, "attachments", &api, line, detail),
            "config" => push_use(&mut analysis.config, facts, m, "config", &api, line, detail),
            "reflection" => {
                push_use(&mut analysis.reflection, facts, m, "reflection", &api, line, detail.clone());
                analysis.uncertainties.push(Uncertainty {
                    kind: "reflection".to_owned(),
                    subject: format!("{}.{}", facts.name, m.name),
                    message: format!("{detail}: what it reaches cannot be read from the bytecode"),
                });
            }
            _ => push_use(&mut analysis.dynamic, facts, m, "dynamic", &api, line, detail),
        }
    }
    if m.is_native() {
        analysis.uncertainties.push(Uncertainty {
            kind: "native_method".to_owned(),
            subject: format!("{}.{}", facts.name, m.name),
            message: "native method: its body is not in the class file".to_owned(),
        });
    }
}

/// Marks classes that implement a loader entry point named in the metadata.
pub fn resolve_entrypoints(analysis: &mut Analysis, entrypoints: &[crate::metadata::Entrypoint]) {
    for ep in entrypoints {
        let internal = ep.value.replace('.', "/");
        match analysis.index.get(&internal).copied() {
            Some(i) => {
                let class = &mut analysis.classes[i];
                if !class.entrypoints.contains(&ep.name) {
                    class.entrypoints.push(ep.name.clone());
                }
                class.side = class.side.merge(ep.side);
            }
            None => analysis.uncertainties.push(Uncertainty {
                kind: "entrypoint_class_missing".to_owned(),
                subject: ep.value.clone(),
                message: format!(
                    "entry point {:?} names a class the jar does not contain",
                    ep.name
                ),
            }),
        }
    }
}

/// Checks a mixin config against the classes in the jar.
///
/// `configs` pairs a config's archive path with its JSON text. A class the
/// config lists but the jar does not hold, and a `@Mixin` class no config
/// lists, are both recorded: the first is a broken mod, the second is code
/// that never runs.
pub fn check_mixin_configs(analysis: &mut Analysis, configs: &[(String, String)]) {
    let mut listed: BTreeSet<String> = BTreeSet::new();
    for (path, text) in configs {
        let Ok(Value::Object(root)) = serde_json::from_str::<Value>(text) else {
            analysis.uncertainties.push(Uncertainty {
                kind: "mixin_config_unreadable".to_owned(),
                subject: path.clone(),
                message: "mixin config is not a JSON object".to_owned(),
            });
            continue;
        };
        let package = root
            .get("package")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .replace('.', "/");
        for key in ["mixins", "client", "server", "preLaunch"] {
            let Some(Value::Array(items)) = root.get(key) else {
                continue;
            };
            for item in items.iter().filter_map(Value::as_str) {
                let class = if package.is_empty() {
                    item.replace('.', "/")
                } else {
                    format!("{package}/{}", item.replace('.', "/"))
                };
                listed.insert(class.clone());
                if !analysis.index.contains_key(&class) {
                    analysis.uncertainties.push(Uncertainty {
                        kind: "mixin_class_missing".to_owned(),
                        subject: format!("{path}: {class}"),
                        message: format!(
                            "mixin config {path} lists {class}, which the jar does not contain"
                        ),
                    });
                }
            }
        }
        let refmap = root.get("refmap").and_then(Value::as_str);
        if let Some(refmap) = refmap {
            if !analysis.mixin_refmaps.iter().any(|r| r == refmap) {
                analysis.mixin_refmaps.push(refmap.to_owned());
            }
        }
    }
    for mixin in &analysis.mixins {
        if !listed.contains(&mixin.class) {
            analysis.uncertainties.push(Uncertainty {
                kind: "mixin_not_in_config".to_owned(),
                subject: mixin.class.clone(),
                message: format!(
                    "{} is annotated @Mixin but no mixin config lists it, so it never applies",
                    mixin.class
                ),
            });
        }
    }
}

/// Whether a method name is an obfuscated (SRG or intermediary) name.
pub fn is_obfuscated_method(name: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // `method_<digits>` (intermediary).
    name.strip_prefix("method_").is_some_and(digits)
        // `m_<digits>_` (SRG), but not `m_<anything>_<digits>_`.
        || name
            .strip_prefix("m_")
            .and_then(|s| s.strip_suffix('_'))
            .is_some_and(|s| s.len() > 1 && digits(s))
        // `func_<digits>_<letter>` (SRG), e.g. `func_12345_a`.
        || name
            .strip_prefix("func_")
            .and_then(|s| s.rsplit_once('_'))
            .is_some_and(|(number, suffix)| {
                digits(number) && suffix.len() == 1 && suffix.as_bytes()[0].is_ascii_lowercase()
            })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_kinds() {
        assert_eq!(game_kind("net/minecraft/world/level/block/Block"), Some(GameKind::BlockBehaviour));
        assert_eq!(
            game_kind("net/minecraft/world/level/block/entity/BlockEntity"),
            Some(GameKind::BlockEntity)
        );
        assert_eq!(game_kind("net/minecraft/world/item/Item"), Some(GameKind::ItemBehaviour));
        assert_eq!(game_kind("net/minecraft/client/gui/screens/Screen"), Some(GameKind::Screen));
        assert_eq!(
            game_kind("net/minecraft/client/renderer/blockentity/BlockEntityRenderer"),
            Some(GameKind::Renderer)
        );
        assert_eq!(game_kind("net/minecraft/class_2248"), Some(GameKind::Unread));
        assert_eq!(game_kind("net/minecraft/world/level/Level"), Some(GameKind::Other));
        assert_eq!(game_kind("com/example/Thing"), None);
    }

    #[test]
    fn api_roots() {
        assert_eq!(api_root("net/minecraft/world/item/Item"), "minecraft");
        assert_eq!(api_root("net/fabricmc/api/ModInitializer"), "fabric");
        assert_eq!(api_root("net/minecraftforge/fml/common/Mod"), "forge");
        assert_eq!(api_root("net/neoforged/bus/api/SubscribeEvent"), "neoforge");
        assert_eq!(api_root("org/quiltmc/loader/api/ModInitializer"), "quilt");
        assert_eq!(api_root("org/spongepowered/asm/mixin/Mixin"), "mixin");
        assert_eq!(api_root("java/lang/Object"), "java");
        assert_eq!(api_root("com/example/Thing"), "other");
    }

    #[test]
    fn obfuscated_names() {
        assert!(is_obfuscated_method("m_60503_"));
        assert!(is_obfuscated_method("func_12345_a"));
        assert!(is_obfuscated_method("method_1234"));
        assert!(!is_obfuscated_method("use"));
        assert!(!is_obfuscated_method("func_name_"));
        assert!(!is_obfuscated_method("m_foo_"));
    }

    #[test]
    fn generic_signature_to_kind() {
        let sig = "Lnet/neoforged/neoforge/registries/DeferredRegister<Lnet/minecraft/world/level/block/Block;>;";
        assert_eq!(generic_game_kind(sig), Some(GameKind::BlockBehaviour));
    }

    #[test]
    fn side_of_references() {
        let refs: BTreeSet<String> = ["net/minecraft/client/Minecraft".to_owned()].into();
        assert_eq!(side_of_refs(&refs), Side::Client);
        let refs: BTreeSet<String> = ["net/minecraft/server/MinecraftServer".to_owned()].into();
        assert_eq!(side_of_refs(&refs), Side::Server);
        let refs: BTreeSet<String> = [
            "net/minecraft/client/Minecraft".to_owned(),
            "net/minecraft/server/MinecraftServer".to_owned(),
        ]
        .into();
        assert_eq!(side_of_refs(&refs), Side::Both);
        assert_eq!(side_of_refs(&BTreeSet::new()), Side::Both);
    }
}
