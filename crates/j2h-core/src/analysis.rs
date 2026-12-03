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
    /// The instruction's offset in the method's code.
    pub offset: u32,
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
    pub class: String,
    pub method: String,
    pub descriptor: String,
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

fn method_facts(m: &Method, cp: &ConstantPool, bootstrap: &[BootstrapMethod]) -> MethodFacts {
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
    for insn in &code.instructions {
        let line = code.line_of(insn.offset);
        match insn.opcode {
            0xb6 | 0xb7 | 0xb8 | 0xb9 => {
                let Some(index) = insn.cp_index() else {
                    continue;
                };
                let Some((owner, name, desc)) = cp.member_ref(index) else {
                    continue;
                };
                let kind = match insn.opcode {
                    0xb6 => CallKind::Virtual,
                    0xb7 => CallKind::Special,
                    0xb8 => CallKind::Static,
                    _ => CallKind::Interface,
                };
                facts.calls.push(CallRef {
                    owner: owner.to_owned(),
                    name: name.to_owned(),
                    descriptor: desc.to_owned(),
                    kind,
                    offset: insn.offset,
                    line,
                });
            }
            0xba => {
                let Some(Cp::InvokeDynamic { bsm, nat }) = insn.cp_index().and_then(|i| cp.get(i))
                else {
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
                    offset: insn.offset,
                    line,
                });
            }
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
) -> ClassFacts {
    let methods: Vec<MethodFacts> = file
        .methods
        .iter()
        .map(|m| method_facts(m, &file.cp, &file.bootstrap_methods))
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
    facts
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
                let facts = analyze_class(file, &own, &dep_index);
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
    link_registration_values(&classes_snapshot, &own, &mut analysis);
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
    // Look back at what produced the argument of each call: the call sites,
    // field reads and dynamic sites of the method, in code order.
    let mut last_indy: Option<IndySite> = None;
    let mut last_static_field: Option<FieldRef> = None;
    let mut timeline: Vec<(u32, TimelineItem)> = Vec::new();
    timeline.extend(m.calls.iter().enumerate().map(|(i, c)| (c.offset, TimelineItem::Call(i))));
    timeline.extend(
        m.field_refs
            .iter()
            .enumerate()
            .map(|(i, f)| (f.offset, TimelineItem::Field(i))),
    );
    timeline.extend(m.indy.iter().enumerate().map(|(i, s)| (s.offset, TimelineItem::Indy(i))));
    timeline.sort_by_key(|(offset, _)| *offset);
    for (_, item) in timeline {
        match item {
            TimelineItem::Indy(i) => last_indy = Some(m.indy[i].clone()),
            TimelineItem::Field(i) => {
                if m.field_refs[i].kind == FieldRefKind::GetStatic {
                    last_static_field = Some(m.field_refs[i].clone());
                }
            }
            TimelineItem::Call(i) => {
                let call = &m.calls[i];
                // 2. `EVENT_BUS.addListener(listener)`.
                if call.name == "addListener"
                    && simple_name(&call.owner) == "IEventBus"
                    && call.descriptor.starts_with("(Ljava/util/function/Consumer;")
                {
                    let event = last_indy.as_ref().and_then(|s| s.impl_first_param());
                    match event {
                        Some(event) => analysis.events.push(EventSubscription {
                            event,
                            mechanism: EventMechanism::BusListener,
                            class: facts.name.clone(),
                            method: m.name.clone(),
                            descriptor: m.descriptor.clone(),
                            mutates_outcome: mutates,
                            line: call.line,
                            confidence: Confidence::High,
                            evidence: format!(
                                "{}.addListener with {} {}",
                                call.owner,
                                last_indy
                                    .as_ref()
                                    .map(|s| format!("{} {}", s.impl_owner.clone().unwrap_or_default(), s.impl_name.clone().unwrap_or_default()))
                                    .unwrap_or_default(),
                                last_indy.as_ref().and_then(|s| s.impl_descriptor.clone()).unwrap_or_default()
                            ),
                        }),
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
                    // The listener interface the dynamic call site produces is
                    // the event type, when the listener is a lambda or a
                    // method reference passed straight to `register`.
                    let produced = last_indy.as_ref().and_then(|s| s.produced_type());
                    let (event, confidence, evidence) = match produced {
                        Some(t) if !t.starts_with("java/") => (
                            t.clone(),
                            Confidence::High,
                            format!(
                                "{}.register with a listener of type {}",
                                call.owner, t
                            ),
                        ),
                        _ => {
                            // The field's generic type is in the API's class
                            // file, not in the mod's.
                            let field = last_static_field.clone();
                            let from_signature = field.as_ref().and_then(|f| {
                                let class = deps.get(&f.owner)?;
                                let field = class.fields.iter().find(|x| x.name == f.name)?;
                                let sig = field.signature.as_deref()?;
                                let start = sig.find("Lnet/")?;
                                let rest = &sig[start + 1..];
                                let end = rest.find(';')?;
                                Some(rest[..end].to_owned())
                            });
                            match (from_signature, field) {
                                (Some(event), Some(f)) => (
                                    event.clone(),
                                    Confidence::Medium,
                                    format!(
                                        "{}.{} is Event<{}> by its signature in the dependency",
                                        f.owner, f.name, event
                                    ),
                                ),
                                (None, Some(f)) => {
                                    analysis.uncertainties.push(Uncertainty {
                                        kind: "event_generic_unresolved".to_owned(),
                                        subject: format!("{}.{}", f.owner, f.name),
                                        message: format!(
                                            "{}.{} is an Event<T> whose type argument is not in the mod's bytecode; give the dependency jar to resolve it",
                                            f.owner, f.name
                                        ),
                                    });
                                    (
                                        format!("{}.{}", f.owner, f.name),
                                        Confidence::Low,
                                        format!(
                                            "{}.{} is an Event<T>; its type argument is unknown",
                                            f.owner, f.name
                                        ),
                                    )
                                }
                                (None, None) => (
                                    call.owner.clone(),
                                    Confidence::Low,
                                    "Event.register call with no field read before it".to_owned(),
                                ),
                                (Some(event), None) => (event, Confidence::Medium, String::new()),
                            }
                        }
                    };
                    analysis.events.push(EventSubscription {
                        event,
                        mechanism,
                        class: facts.name.clone(),
                        method: m.name.clone(),
                        descriptor: m.descriptor.clone(),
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
                    if let Some(listener) = class_of_descriptor(
                        call.descriptor
                            .trim_start_matches('(')
                            .trim_end_matches(")V"),
                    ) {
                        let api = api_root(listener);
                        if matches!(api, "fabric" | "quilt" | "forge" | "neoforge") {
                            analysis.events.push(EventSubscription {
                                event: listener.to_owned(),
                                mechanism: EventMechanism::StaticRegister,
                                class: facts.name.clone(),
                                method: m.name.clone(),
                                descriptor: m.descriptor.clone(),
                                mutates_outcome: mutates,
                                line: call.line,
                                confidence: Confidence::High,
                                evidence: format!(
                                    "{}.register takes a {} listener",
                                    call.owner, listener
                                ),
                            });
                        }
                    }
                }
            }
        }
    }
    let _ = own;
}

enum TimelineItem {
    Call(usize),
    Field(usize),
    Indy(usize),
}

fn registry_field_before(m: &MethodFacts, at: u32) -> Option<String> {
    m.field_refs
        .iter()
        .rev()
        .find(|f| {
            f.kind == FieldRefKind::GetStatic
                && f.owner.ends_with("/Registries")
                && f.offset < at
        })
        .map(|f| f.name.clone())
}

/// The strings loaded between two code offsets, in code order.
fn strings_between(m: &MethodFacts, after: u32, before: u32) -> Vec<String> {
    m.string_sites
        .iter()
        .filter(|(o, _)| *o >= after && *o < before)
        .map(|(_, s)| s.clone())
        .collect()
}

fn detect_registrations(
    facts: &ClassFacts,
    m: &MethodFacts,
    classes: &[ClassFacts],
    analysis: &mut Analysis,
) {
    // The id of a `Registry.register` call is built from the string constants
    // loaded since the previous such call.
    let mut previous_register = 0u32;
    for call in &m.calls {
        // `Registry.register(Registries.BLOCK, id, value)`.
        if call.kind == CallKind::Static
            && call.owner == "net/minecraft/core/Registry"
            && call.name == "register"
        {
            let registry = registry_field_before(m, call.offset);
            let strings = strings_between(m, previous_register, call.offset);
            previous_register = call.offset;
            let id = match strings.as_slice() {
                [.., one] if one.contains(':') => Some(one.clone()),
                [.., namespace, path] => Some(format!("{namespace}:{path}")),
                _ => None,
            };
            analysis.registrations.push(Registration {
                kind: RegistrationKind::RegistryRegister,
                registry,
                id,
                value_class: None,
                class: facts.name.clone(),
                method: m.name.clone(),
                offset: call.offset,
                line: call.line,
                confidence: Confidence::Medium,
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
                registry: registry_field_before(m, call.offset),
                id: m.strings().first().cloned(),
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
            // The registry is the generic argument of the field that was read.
            let registry = m
                .field_refs
                .iter()
                .rev()
                .find(|f| {
                    f.kind == FieldRefKind::GetStatic
                        && f.owner == facts.name
                        && f.offset < call.offset
                })
                .and_then(|f| facts.field(&f.name))
                .and_then(|f| f.signature.as_deref())
                .and_then(generic_game_kind)
                .map(|k| k.as_str().to_owned());
            let name = m
                .string_sites
                .iter()
                .rev()
                .find(|(o, _)| *o < call.offset)
                .map(|(_, s)| s.clone());
            analysis.registrations.push(Registration {
                kind: RegistrationKind::DeferredRegisterEntry,
                registry,
                id: name,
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

/// Finds the class each registration registers.
///
/// The registered value is not a parameter type of `register`, so it is
/// traced one step back: the mod's static field that was read before the
/// call, the supplier lambda's body, or the `new` in the same stretch of code.
fn link_registration_values(
    classes: &[ClassFacts],
    own: &BTreeSet<String>,
    analysis: &mut Analysis,
) {
    // `owner.field` -> the class instantiated and stored there in `<clinit>`.
    let mut field_values: BTreeMap<String, String> = BTreeMap::new();
    for c in classes {
        let Some(clinit) = c.method("<clinit>", "()V") else {
            continue;
        };
        for (offset, field) in &clinit.static_stores {
            let value = clinit
                .new_sites
                .iter()
                .rev()
                .find(|(o, _)| o < offset)
                .map(|(_, name)| name.clone());
            if let Some(value) = value {
                if own.contains(&value) {
                    field_values.insert(format!("{}.{}", c.name, field), value);
                }
            }
        }
    }
    let by_name: BTreeMap<&str, &ClassFacts> =
        classes.iter().map(|c| (c.name.as_str(), c)).collect();
    // The first class a method instantiates.
    let first_new = |class: &str, method: &str| -> Option<String> {
        let c = by_name.get(class)?;
        c.methods
            .iter()
            .find(|m| m.name == method)
            .and_then(|m| m.new_sites.first())
            .map(|(_, name)| name.clone())
    };
    for reg in &mut analysis.registrations {
        if reg.value_class.is_some() {
            continue;
        }
        let Some(class) = by_name.get(reg.class.as_str()) else {
            continue;
        };
        let Some(method) = class.methods.iter().find(|m| m.name == reg.method) else {
            continue;
        };
        let offset = reg.offset;
        match reg.kind {
            RegistrationKind::RegistryRegister => {
                // The mod's own static field read just before the call.
                let field = method
                    .static_loads
                    .iter()
                    .rev()
                    .find(|(o, f)| *o < offset && f.starts_with(&format!("{}.", reg.class)))
                    .map(|(_, f)| f.clone());
                if let Some(field) = &field {
                    if let Some(value) = field_values.get(field) {
                        reg.value_class = Some(value.clone());
                        reg.evidence
                            .push_str(&format!("; registers {field}, initialised with new {value}"));
                        continue;
                    }
                }
                // Otherwise a class instantiated since the previous register.
                let previous = method
                    .calls
                    .iter()
                    .filter(|c| {
                        c.owner == "net/minecraft/core/Registry"
                            && c.name == "register"
                            && c.offset < offset
                    })
                    .map(|c| c.offset)
                    .max()
                    .unwrap_or(0);
                if let Some((_, value)) = method
                    .new_sites
                    .iter()
                    .find(|(o, n)| *o >= previous && *o < offset && own.contains(n))
                {
                    reg.value_class = Some(value.clone());
                    reg.evidence
                        .push_str(&format!("; registers new {value}"));
                }
            }
            RegistrationKind::DeferredRegisterEntry => {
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
                let value = target
                    .methods
                    .iter()
                    .find(|m| m.id() == method_id)
                    .and_then(|m| m.new_sites.iter().find(|(_, n)| own.contains(n)))
                    .map(|(_, n)| n.clone())
                    .or_else(|| first_new(owner, name));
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
