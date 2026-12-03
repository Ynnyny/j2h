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

/// Whether the subscription of `event` cancels it or replaces its result.
fn mutates_outcome(analysis: &Analysis, event: &str) -> bool {
    let found: Vec<bool> = analysis
        .events
        .iter()
        .filter(|e| e.event == event)
        .map(|e| e.mutates_outcome)
        .collect();
    assert!(!found.is_empty(), "no subscription of {event}");
    assert!(
        found.iter().all(|m| *m == found[0]),
        "{event}: subscriptions disagree on mutates_outcome: {found:?}"
    );
    found[0]
}

fn ir(name: &str) -> j2h_core::ir::JavaHorizonIr {
    let (loaded, analysis) = analyze(name);
    j2h_core::features::build(
        &loaded,
        &analysis,
        j2h_core::ir::Generator {
            name: "java2horizon".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        },
        Limits::default(),
    )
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
    // The static field read before the call is initialised with a vanilla
    // Block: a block of the game registered under the mod's id.
    assert_eq!(
        block.value_class.as_deref(),
        Some("net/minecraft/world/level/block/Block")
    );
    let ore = by_id("fabric_basic:ruby_ore");
    assert_eq!(ore.registry.as_deref(), Some("BLOCK"));
    assert_eq!(ore.value_class.as_deref(), Some("com/example/fabric_basic/RubyOreBlock"));
    let item = by_id("fabric_basic:ruby");
    assert_eq!(item.registry.as_deref(), Some("ITEM"));
    // The item field is initialised with the mod's own class.
    assert_eq!(item.value_class.as_deref(), Some("com/example/fabric_basic/RubyItem"));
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
    assert_eq!(entry.registry.as_deref(), Some("BLOCK"));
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
    assert!(has_event(
        &analysis,
        "net/neoforged/neoforge/event/entity/player/PlayerInteractEvent",
        EventMechanism::BusListener,
        "com/example/neoforge_basic/NeoForgeBasic",
        "<init>"
    ));
    assert_eq!(analysis.events.len(), 5, "{:?}", analysis.events);
    // The annotated method cancels the event in its own body; the listener
    // added as a method reference cancels it in the referenced method.
    assert!(mutates_outcome(
        &analysis,
        "net/neoforged/neoforge/event/level/BlockEvent$BreakEvent"
    ));
    assert!(mutates_outcome(
        &analysis,
        "net/neoforged/neoforge/event/entity/player/PlayerInteractEvent"
    ));
    assert!(!mutates_outcome(
        &analysis,
        "net/neoforged/neoforge/event/tick/ServerTickEvent$Post"
    ));
    assert!(!mutates_outcome(
        &analysis,
        "net/neoforged/neoforge/event/RegisterCommandsEvent"
    ));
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
fn every_fixture_builds_a_consistent_ir() {
    for name in ALL_FIXTURES {
        let ir = ir(name);
        assert_eq!(ir.totals.features, ir.features.len(), "{name}");
        let ids: BTreeSet<&str> = ir.features.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids.len(), ir.features.len(), "{name}: duplicate feature id");
        for feature in &ir.features {
            assert_eq!(
                feature.id,
                format!("{}:{}", feature.kind.as_str(), feature.name),
                "{name}"
            );
            for dependency in &feature.depends_on {
                assert_ne!(dependency, &feature.id, "{name}: {} depends on itself", feature.id);
                assert!(
                    ids.contains(dependency.as_str()),
                    "{name}: {} depends on unknown feature {dependency}",
                    feature.id
                );
            }
            assert!(!feature.source.is_empty(), "{name}: {} has no source", feature.id);
        }
        // The report survives a trip through JSON and back.
        let text = serde_json::to_string(&ir).expect("ir json");
        let back = j2h_core::ir::JavaHorizonIr::from_json(&text).expect("ir from json");
        assert_eq!(back, ir, "{name}");
    }
}

#[test]
fn fabric_basic_ir() {
    let ir = ir("fabric-basic.jar");
    // One feature per registered id, not one per class that implements it.
    for id in [
        "block:fabric_basic:ruby_block",
        "block:fabric_basic:ruby_ore",
        "item:fabric_basic:ruby",
    ] {
        let feature = ir.feature(id).unwrap_or_else(|| panic!("no feature {id}"));
        assert_eq!(feature.proposed_route, j2h_core::ir::Route::Content);
    }
    assert!(ir.feature("item:com/example/fabric_basic/RubyItem").is_none());
    assert!(ir.feature("structure:fabric_basic:ruby_tower").is_some());
    // The code that makes an item do something belongs to the item.
    let use_item = ir
        .feature("behaviour:com/example/fabric_basic/RubyItem/use")
        .expect("use behaviour");
    assert_eq!(use_item.depends_on, ["item:fabric_basic:ruby"]);
    assert_eq!(use_item.proposed_route, j2h_core::ir::Route::Hooks);
    // The entry point depends on what it sets up, not the other way round.
    let entry = ir
        .feature("entry_point:com/example/fabric_basic/ExampleMod")
        .expect("entry point");
    assert!(entry
        .depends_on
        .contains(&"command:com/example/fabric_basic/ExampleMod.onInitialize".to_owned()));
    assert!(!entry
        .depends_on
        .contains(&"entry_point:com/example/fabric_basic/ExampleClient".to_owned()));
    // A lambda is called by the game, not by the method that makes it.
    let command = ir
        .feature("event_handler:net/fabricmc/fabric/api/command/v2/CommandRegistrationCallback/com/example/fabric_basic/ExampleMod.lambda$onInitialize$0")
        .expect("command callback");
    assert!(command.depends_on.is_empty(), "{:?}", command.depends_on);
    // Reflection is the one thing no route covers.
    assert_eq!(
        ir.feature("reflection:com/example/fabric_basic/ExampleMod.onInitialize")
            .expect("reflection")
            .proposed_route,
        j2h_core::ir::Route::Gap
    );
}

#[test]
fn content_only_ir_links_data_to_data() {
    let ir = ir("content-only.jar");
    let placed = ir
        .feature("worldgen:content_only:placed_feature/ruby_vein")
        .expect("placed feature");
    assert!(
        placed
            .depends_on
            .contains(&"worldgen:content_only:feature/ruby_vein".to_owned()),
        "{:?}",
        placed.depends_on
    );
    let recipe = ir
        .feature("recipe:content_only:ruby_block")
        .expect("recipe");
    assert!(recipe
        .depends_on
        .contains(&"block:content_only:ruby_block".to_owned()));
    assert!(recipe.depends_on.contains(&"item:content_only:ruby".to_owned()));
    assert_eq!(ir.totals.by_route.get("content"), Some(&29));
}

#[test]
fn neoforge_basic_ir_marks_cancelling_handlers() {
    let ir = ir("neoforge-basic.jar");
    let handler = ir
        .feature("event_handler:net/neoforged/neoforge/event/entity/player/PlayerInteractEvent/com/example/neoforge_basic/NeoForgeBasic.onInteract")
        .expect("interact handler");
    assert!(handler
        .evidence
        .iter()
        .any(|e| e.contains("cancels the event")));
    assert_eq!(handler.required_capabilities.len(), 1);
    assert_eq!(
        handler.required_capabilities[0].capability,
        "event.playerinteractevent"
    );
    // The renderer is client-side code that never gets a registry id.
    let renderer = ir
        .feature("renderer:com/example/neoforge_basic/client/RubyRenderer")
        .expect("renderer");
    assert_eq!(renderer.side, Side::Client);
    assert_eq!(renderer.proposed_route, j2h_core::ir::Route::Hooks);
}

#[test]
fn event_handlers_carry_the_official_hook_names() {
    use j2h_core::ir::HookHintOrigin;
    let hints = |f: &j2h_core::ir::Feature| -> Vec<(String, HookHintOrigin)> {
        f.required_capabilities[0]
            .hook_hints
            .iter()
            .map(|h| (h.hook.clone(), h.origin))
            .collect()
    };
    let official = |name: &str| (name.to_owned(), HookHintOrigin::OfficialCatalog);
    let neoforge = ir("neoforge-basic.jar");
    let handler = |event: &str| {
        let id = format!(
            "event_handler:{event}/com/example/neoforge_basic/NeoForgeBasic."
        );
        neoforge
            .features
            .iter()
            .find(|f| f.id.starts_with(&id))
            .unwrap_or_else(|| panic!("no handler for {event}"))
            .clone()
    };
    // The catalog declares one hook for both tick phases.
    let tick = handler("net/neoforged/neoforge/event/tick/ServerTickEvent$Post");
    assert_eq!(hints(&tick), [official("server_tick")]);
    assert_eq!(tick.required_capabilities[0].hook_hints[0].via, "ServerTickEvent.Post");
    let commands = handler("net/neoforged/neoforge/event/RegisterCommandsEvent");
    assert_eq!(hints(&commands), [official("register_commands")]);
    // The catalog declares no hook for the older break event. The porter's
    // rename table does: it is BreakBlockEvent since NeoForge 26.1, and the
    // hint says it is hand-written. Payload handler registration is named by
    // neither, and the analyzer says so instead of guessing.
    let break_event = handler("net/neoforged/neoforge/event/level/BlockEvent$BreakEvent");
    assert_eq!(hints(&break_event), [("break_block".to_owned(), HookHintOrigin::HandWritten)]);
    assert_eq!(break_event.required_capabilities[0].hook_hints[0].via, "BreakBlockEvent");
    assert!(break_event.evidence.iter().any(|e| e.contains(
        "hand-written rename (the porter's table, crates/horizon-port-pack/src/events.rs): BlockEvent.BreakEvent is BreakBlockEvent since NeoForge 26.1 -> break_block"
    )));
    let payloads = handler("net/neoforged/neoforge/network/event/RegisterPayloadHandlersEvent");
    assert!(payloads.required_capabilities[0].hook_hints.is_empty());

    // Fabric's end-of-tick callback is one of the four the catalog names.
    let fabric = ir("fabric-basic.jar");
    let client_tick = fabric
        .feature("event_handler:net/fabricmc/fabric/api/client/event/lifecycle/v1/ClientTickEvents$EndTick/com/example/fabric_basic/ExampleClient.onEndTick")
        .expect("client tick handler");
    assert_eq!(hints(client_tick), [official("client_tick_post")]);
    assert_eq!(
        client_tick.required_capabilities[0].hook_hints[0].via,
        "ClientTickEvents.END_CLIENT_TICK"
    );
}

#[test]
fn callbacks_the_catalog_omits_get_a_hand_written_hint() {
    use j2h_core::ir::HookHintOrigin;
    let fabric = ir("fabric-basic.jar");
    let commands = fabric
        .features
        .iter()
        .find(|f| {
            f.id.starts_with(
                "event_handler:net/fabricmc/fabric/api/command/v2/CommandRegistrationCallback/",
            )
        })
        .expect("command registration handler");
    let hint = &commands.required_capabilities[0].hook_hints[0];
    assert_eq!(hint.hook, "register_commands");
    assert_eq!(hint.origin, HookHintOrigin::HandWritten);
    assert_eq!(hint.via, "RegisterCommandsEvent");
    assert!(commands.evidence.iter().any(|e| e.contains(
        "hand-written mapping (the catalog declares no Fabric counterpart): CommandRegistrationCallback.EVENT -> register_commands, exact"
    )));

    // A Quilt class is matched by its names alone, and the evidence says so.
    let quilt = ir("quilt-basic.jar");
    let commands = quilt
        .feature("event_handler:org/quiltmc/qsl/command/api/CommandRegistrationCallback/com/example/quilt_basic/QuiltedMod.lambda$onInitialize$1")
        .expect("quilt command registration handler");
    let hint = &commands.required_capabilities[0].hook_hints[0];
    assert_eq!(hint.hook, "register_commands");
    assert_eq!(hint.origin, HookHintOrigin::HandWritten);
    assert!(commands
        .evidence
        .iter()
        .any(|e| e.contains("matched by its names alone")));

    // The stub's listener interface has a name no mapping was written for:
    // no hint, and no guess.
    let tick = quilt
        .feature("event_handler:org/quiltmc/qsl/lifecycle/api/event/ServerTickEvents$End/com/example/quilt_basic/QuiltedMod.lambda$onInitialize$0")
        .expect("quilt server tick handler");
    assert!(tick.required_capabilities[0].hook_hints.is_empty());
    assert!(tick
        .evidence
        .iter()
        .any(|e| e.contains("no hand-written mapping exists for ServerTickEvents.End either")));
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
