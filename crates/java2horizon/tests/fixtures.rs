//! Integration tests over real mod jars.
//!
//! The fixtures under `tests/fixtures` are built by `fixtures/build.sh` from
//! Java sources with `javac`; the jars are committed so the tests need no JDK.
//! `stub-api.jar` holds compile-only stand-ins for the loader APIs the fixture
//! mods use and is passed to the analyzer as a dependency jar, the way a real
//! Fabric API or NeoForge jar would be.

use std::collections::BTreeSet;
use std::path::PathBuf;

use j2h_core::analysis::{Analysis, Confidence, EventMechanism, GameKind, RegistrationKind};
use j2h_core::archive::Limits;
use j2h_core::intake::{self, ClassEntry, LoadedMod, ResourceKind};
use j2h_core::metadata::{DepKind, Loader, Side};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn load(name: &str) -> LoadedMod {
    LoadedMod::open(&fixture(name), Limits::default())
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn stub_api() -> Vec<ClassEntry> {
    intake::read_classes(&fixture("stub-api.jar"), Limits::default()).expect("stub-api.jar")
}

fn analyze(name: &str) -> (LoadedMod, Analysis) {
    let loaded = load(name);
    let deps = stub_api();
    let inputs: Vec<_> = deps
        .iter()
        .map(|c| j2h_core::analysis::Input {
            name: &c.path,
            bytes: &c.bytes,
        })
        .collect();
    let analysis = loaded.analyze(&inputs);
    (loaded, analysis)
}

fn class<'a>(analysis: &'a Analysis, name: &str) -> &'a j2h_core::analysis::ClassFacts {
    analysis
        .classes
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("class {name} not found"))
}

fn has_event(
    analysis: &Analysis,
    event: &str,
    mechanism: EventMechanism,
    class: &str,
    method: &str,
) -> bool {
    analysis.events.iter().any(|e| {
        e.event == event && e.mechanism == mechanism && e.class == class && e.method == method
    })
}

const ALL_FIXTURES: [&str; 7] = [
    "fabric-basic.jar",
    "fabric-mixin.jar",
    "forge-basic.jar",
    "neoforge-basic.jar",
    "quilt-basic.jar",
    "content-only.jar",
    "content-legacy.jar",
];

#[test]
fn every_fixture_loads_cleanly() {
    for name in ALL_FIXTURES {
        let loaded = load(name);
        assert!(
            loaded.refused_paths.is_empty(),
            "{name}: refused {:?}",
            loaded.refused_paths
        );
        assert!(
            loaded.metadata.warnings.is_empty(),
            "{name}: warnings {:?}",
            loaded.metadata.warnings
        );
        assert!(!loaded.metadata.id.is_empty(), "{name}: no mod id");
        assert_eq!(loaded.sha256.len(), 64, "{name}: sha256 length");
        assert!(
            loaded.sha256.chars().all(|c| c.is_ascii_hexdigit()),
            "{name}: sha256 is not hex"
        );
    }
}

#[test]
fn fabric_basic_metadata() {
    let m = load("fabric-basic.jar").metadata;
    assert_eq!(m.loader, Loader::Fabric);
    assert_eq!(m.id, "fabric_basic");
    assert_eq!(m.name.as_deref(), Some("Fabric Basic"));
    assert_eq!(m.version.as_deref(), Some("1.2.0"));
    assert_eq!(m.authors, ["Alice", "Bob"]);
    assert_eq!(m.license.as_deref(), Some("MIT"));
    assert_eq!(m.environment, Side::Both);
    assert_eq!(m.minecraft.as_deref(), Some("26.3"));
    assert_eq!(m.java.as_deref(), Some(">=21"));
    assert_eq!(m.platform_version.as_deref(), Some(">=0.19.0"));
    assert_eq!(m.contact.get("issues").map(String::as_str), Some("https://example.invalid/fabric-basic/issues"));
    assert_eq!(m.access_widener.as_deref(), Some("fabric_basic.classtweaker"));
    assert_eq!(m.nested_jars, ["META-INF/jars/inner.jar"]);
    assert_eq!(m.sources, ["fabric.mod.json"]);
    // The loader itself, Minecraft and Java are not mod dependencies.
    assert_eq!(dep_id_kinds(&m), [("fabric-api", DepKind::Required), ("modmenu", DepKind::Suggested)]);
    let main = m.entrypoints.iter().find(|e| e.name == "main").expect("main entry point");
    assert_eq!(main.value, "com.example.fabric_basic.ExampleMod");
    assert_eq!(main.side, Side::Both);
    let client = m.entrypoints.iter().find(|e| e.name == "client").expect("client entry point");
    assert_eq!(client.value, "com.example.fabric_basic.ExampleClient");
    assert_eq!(client.side, Side::Client);
}

fn dep_id_kinds(m: &j2h_core::metadata::ModMetadata) -> Vec<(&str, DepKind)> {
    m.dependencies
        .iter()
        .map(|d| (d.id.as_str(), d.kind))
        .collect()
}

#[test]
fn fabric_basic_inventory() {
    let loaded = load("fabric-basic.jar");
    assert_eq!(loaded.classes.len(), 5);
    let counts = loaded.resource_counts();
    assert_eq!(counts["blockstate"], 2);
    assert_eq!(counts["block_model"], 2);
    assert_eq!(counts["item_model"], 1);
    assert_eq!(counts["item_definition"], 1);
    assert_eq!(counts["lang"], 1);
    assert_eq!(counts["texture"], 17);
    assert_eq!(counts["recipe"], 1);
    assert_eq!(counts["loot_table"], 1);
    assert_eq!(counts["tag"], 2);
    assert_eq!(counts["worldgen"], 1);
    assert_eq!(counts["structure"], 1);
    assert_eq!(counts["sounds"], 1);
    assert_eq!(counts["access_widener"], 1);
    assert_eq!(counts["nested_jar"], 1);
    let namespaces: BTreeSet<String> = loaded.namespaces();
    assert_eq!(
        namespaces,
        ["fabric_basic", "minecraft"].map(String::from).into_iter().collect()
    );
    let blockstates: Vec<&str> = loaded
        .resources_of(ResourceKind::Blockstate)
        .map(|r| r.name())
        .collect();
    assert_eq!(blockstates, ["ruby_block", "ruby_ore"]);
    // The tag that adds to a vanilla tag keeps the vanilla namespace.
    let vanilla_tag = loaded
        .resources_of(ResourceKind::Tag)
        .find(|r| r.namespace.as_deref() == Some("minecraft"))
        .expect("vanilla tag");
    assert_eq!(vanilla_tag.relative.as_deref(), Some("tags/block/mineable/pickaxe.json"));
}

#[test]
fn fabric_basic_classes() {
    let (_, analysis) = analyze("fabric-basic.jar");
    assert_eq!(analysis.classes.len(), 5);
    let ore = class(&analysis, "com/example/fabric_basic/RubyOreBlock");
    assert_eq!(ore.external_super.as_deref(), Some("net/minecraft/world/level/block/Block"));
    assert_eq!(ore.game_kind, Some(GameKind::BlockBehaviour));
    assert_eq!(ore.source_file.as_deref(), Some("RubyOreBlock.java"));
    assert_eq!(ore.java_major, 55);
    let item = class(&analysis, "com/example/fabric_basic/RubyItem");
    assert_eq!(item.game_kind, Some(GameKind::ItemBehaviour));
    let client = class(&analysis, "com/example/fabric_basic/ExampleClient");
    assert_eq!(client.side, Side::Client);
    assert_eq!(client.entrypoints, ["client"]);
    let main = class(&analysis, "com/example/fabric_basic/ExampleMod");
    assert_eq!(main.entrypoints, ["main"]);
    assert_eq!(main.side, Side::Both);
    let payload = class(&analysis, "com/example/fabric_basic/RubyPayload");
    assert_eq!(
        payload.game_interfaces,
        ["net/minecraft/network/packet/CustomPayload"]
    );
    // The stub API jar was read into the analyzer's dependency index.
    assert!(analysis.dependency_classes > 50, "{}", analysis.dependency_classes);
}

#[test]
fn fabric_basic_events() {
    let (_, analysis) = analyze("fabric-basic.jar");
    assert_eq!(analysis.events.len(), 2, "{:?}", analysis.events);
    assert!(has_event(
        &analysis,
        "net/fabricmc/fabric/api/client/event/lifecycle/v1/ClientTickEvents$EndTick",
        EventMechanism::FabricEvent,
        "com/example/fabric_basic/ExampleClient",
        "onInitializeClient"
    ));
    assert!(has_event(
        &analysis,
        "net/fabricmc/fabric/api/command/v2/CommandRegistrationCallback",
        EventMechanism::FabricEvent,
        "com/example/fabric_basic/ExampleMod",
        "onInitialize"
    ));
    assert!(analysis.events.iter().all(|e| e.confidence == Confidence::High));
}

#[test]
fn fabric_basic_registrations() {
    let (_, analysis) = analyze("fabric-basic.jar");
    let by_id = |id: &str| {
        analysis
            .registrations
            .iter()
            .find(|r| r.id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("registration {id}"))
    };
    let block = by_id("fabric_basic:ruby_block");
    assert_eq!(block.kind, RegistrationKind::RegistryRegister);
    assert_eq!(block.registry.as_deref(), Some("BLOCK"));
    // The block is held in a static field typed as the game's Block, so its
    // class is not in the bytecode at this call.
    assert_eq!(block.value_class, None);
    let ore = by_id("fabric_basic:ruby_ore");
    assert_eq!(ore.registry.as_deref(), Some("BLOCK"));
    assert_eq!(ore.value_class.as_deref(), Some("com/example/fabric_basic/RubyOreBlock"));
    let item = by_id("fabric_basic:ruby");
    assert_eq!(item.registry.as_deref(), Some("ITEM"));
    let game_objects: BTreeSet<&str> = analysis
        .registrations
        .iter()
        .filter(|r| r.kind == RegistrationKind::GameObject)
        .filter_map(|r| r.value_class.as_deref())
        .collect();
    assert!(game_objects.contains("com/example/fabric_basic/RubyItem"));
    assert!(game_objects.contains("com/example/fabric_basic/RubyOreBlock"));
}

#[test]
fn fabric_basic_reflection_is_recorded() {
    let (_, analysis) = analyze("fabric-basic.jar");
    assert!(
        analysis
            .reflection
            .iter()
            .any(|u| u.api == "java/lang/Class.forName")
    );
    assert!(
        analysis
            .uncertainties
            .iter()
            .any(|u| u.kind == "reflection" && u.subject.ends_with("ExampleMod.onInitialize"))
    );
}

#[test]
fn fabric_basic_dependencies_and_api_usage() {
    let (_, analysis) = analyze("fabric-basic.jar");
    let deps = &analysis.class_dependencies["com/example/fabric_basic/ExampleMod"];
    for expected in [
        "net/minecraft/core/Registry",
        "net/minecraft/core/registries/Registries",
        "net/minecraft/util/Identifier",
        "net/fabricmc/fabric/api/command/v2/CommandRegistrationCallback",
        "net/fabricmc/fabric/api/networking/v1/PayloadTypeRegistry",
        "com/example/fabric_basic/RubyOreBlock",
    ] {
        assert!(deps.contains(expected), "{expected} missing from {deps:?}");
    }
    // Everything the mod names is in the mod, the stub API or the JDK.
    assert!(
        analysis.unresolved_classes.is_empty(),
        "{:?}",
        analysis.unresolved_classes
    );
    let roots: BTreeSet<&str> = analysis.api_usage.keys().map(String::as_str).collect();
    assert_eq!(
        roots,
        ["fabric", "java", "minecraft"].into_iter().collect::<BTreeSet<_>>()
    );
    assert!(analysis.api_usage["minecraft"].classes.contains("net/minecraft/world/level/block/Block"));
    // The lambda for the command callback is reached through invokedynamic.
    assert!(analysis.call_graph.iter().any(|e| {
        e.from_method == "onInitialize()V" && e.to_method.starts_with("lambda$onInitialize$0")
    }));
    assert!(!analysis.networking.is_empty());
    assert!(!analysis.commands.is_empty());
}

#[test]
fn fabric_mixin_mixins() {
    let (loaded, analysis) = analyze("fabric-mixin.jar");
    assert_eq!(loaded.metadata.mixins.len(), 1);
    assert_eq!(loaded.metadata.mixins[0].config, "fabric_mixin.mixins.json");
    assert_eq!(loaded.resource_counts()["mixin_config"], 1);
    assert_eq!(loaded.resource_counts()["refmap"], 1);
    assert_eq!(analysis.mixins.len(), 1);
    let mixin = &analysis.mixins[0];
    assert_eq!(mixin.class, "com/example/fabric_mixin/mixin/BlockMixin");
    assert_eq!(mixin.targets, ["net/minecraft/world/level/block/Block"]);
    assert_eq!(mixin.shadows, 1);
    assert_eq!(analysis.mixin_refmaps, ["fabric_mixin-refmap.json"]);
    let kinds: Vec<&str> = mixin.handlers.iter().map(|h| h.kind.as_str()).collect();
    assert_eq!(kinds, ["Inject", "Redirect", "ModifyArg", "Overwrite"]);
    let inject = &mixin.handlers[0];
    assert_eq!(inject.method, "onUse");
    assert_eq!(inject.target_methods, ["use"]);
    assert_eq!(inject.at, ["HEAD"]);
    assert!(inject.cancellable);
    let redirect = &mixin.handlers[1];
    assert_eq!(
        redirect.at,
        ["INVOKE", "Lnet/minecraft/world/level/Level;isClientSide()Z"]
    );
    let overwrite = &mixin.handlers[3];
    assert_eq!(overwrite.method, "defaultBlockState");
    for kind in ["mixin_not_in_config", "mixin_class_missing", "mixin_config_missing"] {
        assert!(
            !analysis.uncertainties.iter().any(|u| u.kind == kind),
            "unexpected {kind}: {:?}",
            analysis.uncertainties
        );
    }
}

#[test]
fn forge_basic_metadata() {
    let m = load("forge-basic.jar").metadata;
    assert_eq!(m.loader, Loader::Forge);
    assert_eq!(m.id, "forge_basic");
    // `${file.jarVersion}` is filled from the manifest.
    assert_eq!(m.version.as_deref(), Some("2.1.0"));
    assert_eq!(m.license.as_deref(), Some("MIT"));
    assert_eq!(m.authors, ["Alice"]);
    assert_eq!(m.minecraft.as_deref(), Some("[1.21.1,)"));
    assert_eq!(m.loader_version.as_deref(), Some("[52,)"));
    assert_eq!(m.access_transformer.as_deref(), Some("forge_basic_at.cfg"));
    assert_eq!(m.sources, ["META-INF/mods.toml", "META-INF/MANIFEST.MF"]);
    let jei = dep_id_kinds(&m);
    assert_eq!(jei, [("jei", DepKind::Optional)]);
    assert_eq!(m.dependencies[0].side, Some(Side::Client));
}

#[test]
fn forge_basic_code() {
    let (_, analysis) = analyze("forge-basic.jar");
    let main = class(&analysis, "com/example/forge_basic/ForgeBasic");
    assert_eq!(main.mod_id.as_deref(), Some("forge_basic"));
    assert_eq!(main.entrypoints, ["mod"]);
    assert_eq!(analysis.events.len(), 3, "{:?}", analysis.events);
    for event in [
        "net/minecraftforge/event/level/BlockEvent$BreakEvent",
        "net/minecraftforge/event/TickEvent$ServerTickEvent",
        "net/minecraftforge/event/RegisterCommandsEvent",
    ] {
        assert!(
            has_event(
                &analysis,
                event,
                EventMechanism::SubscribeEvent,
                "com/example/forge_basic/ForgeBasic",
                event.rsplit('$').next().unwrap().trim_end_matches("Event")
                    .to_ascii_lowercase()
                    .as_str()
            ) || analysis
                .events
                .iter()
                .any(|e| e.event == event && e.mechanism == EventMechanism::SubscribeEvent),
            "{event} not found"
        );
    }
    let create = analysis
        .registrations
        .iter()
        .find(|r| r.kind == RegistrationKind::DeferredRegister)
        .expect("DeferredRegister.create");
    assert_eq!(create.registry.as_deref(), Some("BLOCK"));
    assert_eq!(create.id.as_deref(), Some("forge_basic"));
    let entry = analysis
        .registrations
        .iter()
        .find(|r| r.kind == RegistrationKind::DeferredRegisterEntry)
        .expect("deferred entry");
    assert_eq!(entry.id.as_deref(), Some("ruby_block"));
    assert_eq!(entry.registry.as_deref(), Some("block_behaviour"));
    assert_eq!(
        entry.value_class.as_deref(),
        Some("net/minecraft/world/level/block/Block")
    );
    assert!(!analysis.config.is_empty());
}

#[test]
fn neoforge_basic_metadata() {
    let m = load("neoforge-basic.jar").metadata;
    assert_eq!(m.loader, Loader::NeoForge);
    assert_eq!(m.id, "neoforge_basic");
    assert_eq!(m.version.as_deref(), Some("1.0.4"));
    assert_eq!(m.license.as_deref(), Some("LGPL-3.0-only"));
    assert_eq!(m.authors, ["Alice", "Bob"]);
    assert_eq!(m.minecraft.as_deref(), Some("[26.1,26.2)"));
    assert_eq!(dep_id_kinds(&m), [("curios", DepKind::Optional)]);
    // The mixin config comes from the manifest, not from the TOML.
    assert_eq!(m.mixins.len(), 1);
    assert_eq!(m.mixins[0].config, "neoforge_basic.mixins.json");
}

#[test]
fn neoforge_basic_code() {
    let (_, analysis) = analyze("neoforge-basic.jar");
    let main = class(&analysis, "com/example/neoforge_basic/NeoForgeBasic");
    assert_eq!(main.mod_id.as_deref(), Some("neoforge_basic"));
    assert!(has_event(
        &analysis,
        "net/neoforged/neoforge/event/level/BlockEvent$BreakEvent",
        EventMechanism::SubscribeEvent,
        "com/example/neoforge_basic/NeoForgeBasic",
        "onBlockBreak"
    ));
    assert!(has_event(
        &analysis,
        "net/neoforged/neoforge/network/event/RegisterPayloadHandlersEvent",
        EventMechanism::SubscribeEvent,
        "com/example/neoforge_basic/NeoForgeBasic",
        "onRegisterPayloads"
    ));
    // Listeners added as method references in the constructor.
    assert!(has_event(
        &analysis,
        "net/neoforged/neoforge/event/tick/ServerTickEvent$Post",
        EventMechanism::BusListener,
        "com/example/neoforge_basic/NeoForgeBasic",
        "<init>"
    ));
    assert!(has_event(
        &analysis,
        "net/neoforged/neoforge/event/RegisterCommandsEvent",
        EventMechanism::BusListener,
        "com/example/neoforge_basic/NeoForgeBasic",
        "<init>"
    ));
    assert_eq!(analysis.events.len(), 4, "{:?}", analysis.events);
    let entity = class(&analysis, "com/example/neoforge_basic/RubyBlockEntity");
    assert_eq!(entity.game_kind, Some(GameKind::BlockEntity));
    let renderer = class(&analysis, "com/example/neoforge_basic/client/RubyRenderer");
    assert_eq!(renderer.side, Side::Client);
    assert_eq!(
        renderer.game_interfaces,
        ["net/minecraft/client/renderer/blockentity/BlockEntityRenderer"]
    );
    assert!(!analysis.capabilities.is_empty());
    assert!(!analysis.attachments.is_empty());
    assert!(!analysis.networking.is_empty());
    assert!(analysis.unresolved_classes.is_empty());
}

#[test]
fn quilt_basic() {
    let (loaded, analysis) = analyze("quilt-basic.jar");
    let m = &loaded.metadata;
    assert_eq!(m.loader, Loader::Quilt);
    assert_eq!(m.id, "quilt_basic");
    assert_eq!(m.version.as_deref(), Some("0.9.0"));
    assert_eq!(m.authors, ["Alice", "Bob"]);
    assert_eq!(dep_id_kinds(m), [("qsl", DepKind::Required)]);
    assert_eq!(m.dependencies[0].version_range.as_deref(), Some(">=10.0.0"));
    // Both blocks declare entry points: `init` for Quilt, `main` for Fabric.
    let names: BTreeSet<&str> = m.entrypoints.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["init", "main"].into_iter().collect::<BTreeSet<_>>());
    let main = class(&analysis, "com/example/quilt_basic/QuiltedMod");
    assert_eq!(main.entrypoints, ["init", "main"]);
    assert_eq!(analysis.events.len(), 2, "{:?}", analysis.events);
    assert!(has_event(
        &analysis,
        "org/quiltmc/qsl/lifecycle/api/event/ServerTickEvents$End",
        EventMechanism::QuiltEvent,
        "com/example/quilt_basic/QuiltedMod",
        "onInitialize"
    ));
    assert!(has_event(
        &analysis,
        "org/quiltmc/qsl/command/api/CommandRegistrationCallback",
        EventMechanism::QuiltEvent,
        "com/example/quilt_basic/QuiltedMod",
        "onInitialize"
    ));
    let registration = analysis
        .registrations
        .iter()
        .find(|r| r.kind == RegistrationKind::RegistryRegister)
        .expect("registration");
    assert_eq!(registration.id.as_deref(), Some("quilt_basic:ruby"));
    assert_eq!(registration.registry.as_deref(), Some("ITEM"));
}

#[test]
fn content_only_has_no_code() {
    let (loaded, analysis) = analyze("content-only.jar");
    assert!(loaded.classes.is_empty());
    assert!(analysis.classes.is_empty());
    assert!(analysis.events.is_empty());
    assert!(analysis.registrations.is_empty());
    let counts = loaded.resource_counts();
    assert_eq!(counts["blockstate"], 11);
    assert_eq!(counts["block_model"], 15);
    assert_eq!(counts["item_definition"], 2);
    assert_eq!(counts["recipe"], 4);
    assert_eq!(counts["loot_table"], 7);
    assert_eq!(counts["tag"], 3);
    assert_eq!(counts["worldgen"], 2);
    let namespaces: BTreeSet<String> = loaded.namespaces();
    assert_eq!(
        namespaces,
        ["c", "content_only", "minecraft"]
            .map(String::from)
            .into_iter()
            .collect()
    );
}

#[test]
fn content_legacy_uses_the_old_data_layout() {
    let loaded = load("content-legacy.jar");
    assert_eq!(loaded.metadata.minecraft.as_deref(), Some("1.20.1"));
    let recipe = loaded
        .resources_of(ResourceKind::Recipe)
        .next()
        .expect("recipe");
    assert_eq!(recipe.path, "data/content_legacy/recipes/ruby_block.json");
    let loot = loaded
        .resources_of(ResourceKind::LootTable)
        .next()
        .expect("loot table");
    assert_eq!(
        loot.relative.as_deref(),
        Some("loot_tables/blocks/ruby_block.json")
    );
    let tags: Vec<&str> = loaded
        .resources_of(ResourceKind::Tag)
        .map(|r| r.relative.as_deref().unwrap_or(""))
        .collect();
    assert_eq!(tags, ["tags/blocks/ruby_blocks.json", "tags/items/rubies.json"]);
}

#[test]
fn analysis_is_deterministic() {
    for name in ALL_FIXTURES {
        let (_, first) = analyze(name);
        let (_, second) = analyze(name);
        let a = serde_json::to_string(&first).expect("serialize");
        let b = serde_json::to_string(&second).expect("serialize");
        assert_eq!(a, b, "{name}: analysis differs between runs");
    }
}

#[test]
fn reports_serialize_as_json() {
    for name in ALL_FIXTURES {
        let (loaded, analysis) = analyze(name);
        let metadata = serde_json::to_value(&loaded.metadata).expect("metadata json");
        assert!(metadata["id"].is_string());
        let report = serde_json::to_value(&analysis).expect("analysis json");
        assert!(report["classes"].is_array());
        assert!(report["events"].is_array());
        let resources = serde_json::to_value(&loaded.resources).expect("resources json");
        assert!(resources.is_array());
    }
}
