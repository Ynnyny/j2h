//! The porter's own result on the fixture mods, checked against the IR.
//!
//! `tests/fixtures/porter/` holds what `horizon-port-pack check` and
//! `horizon-port-pack events` wrote for each fixture jar (see the README
//! there). These tests read those files the way `java2horizon check-carry`
//! does; the porter itself is not needed.

use std::fs;
use std::path::{Path, PathBuf};

use java2horizon::pipeline;
use j2h_core::carry::{self, Answer, CarryCheck, CarryStatus, EventVerdict, PorterOutput};
use j2h_core::ir::{FeatureKind, JavaHorizonIr};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn porter_dir(name: &str) -> PathBuf {
    fixture(&format!("porter/{name}"))
}

/// The IR of a fixture mod, with the stub API as its dependency jar.
fn ir(name: &str) -> JavaHorizonIr {
    pipeline::analyze(&fixture(&format!("{name}.jar")), &[fixture("stub-api.jar")])
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .ir
}

fn check(name: &str) -> CarryCheck {
    let porter = PorterOutput::read(&porter_dir(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    carry::check(&ir(name), &porter)
}

fn feature<'a>(check: &'a CarryCheck, id: &str) -> &'a carry::FeatureCarry {
    check
        .features
        .iter()
        .find(|f| f.id == id)
        .unwrap_or_else(|| panic!("{id} is not in the check"))
}

/// A directory that is removed when the test ends.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("j2h-carry-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Copies a porter output directory, so a test can take a file out of it.
fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create dir");
    for entry in fs::read_dir(from).expect("read dir") {
        let entry = entry.expect("entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy");
        }
    }
}

#[test]
fn content_only_is_fully_accounted_for() {
    let check = check("content-only");
    assert_eq!(check.totals.features, 29);
    assert_eq!(check.totals.missing, 0);
    assert!(check.complete);
    assert!(check.unexpected.is_empty());
    assert_eq!(check.totals.by_status["carried"], 15);
    assert_eq!(check.totals.by_status["declared"], 11);
    assert_eq!(check.totals.by_status["implied"], 1);
    assert_eq!(check.totals.by_status["kept"], 1);
    assert_eq!(check.totals.by_status["left_out"], 1);
    assert_eq!(check.totals.declarations, 11);

    // The block with no vanilla block to copy, and the recipe of a type
    // Horizon does not have: the two lines of the porter's `skipped`.
    assert_eq!(check.porter.as_ref().map(|p| p.skipped.len()), Some(2));
    let crate_block = feature(&check, "block:content_only:ruby_crate");
    assert_eq!(crate_block.status, CarryStatus::LeftOut);
    assert_eq!(
        crate_block.reason.as_deref(),
        Some("no template for properties [facing, locked, open, powered, waterlogged]")
    );
    let custom = feature(&check, "recipe:content_only:ruby_custom");
    assert_eq!(custom.status, CarryStatus::Kept);
    assert!(custom.reason.as_deref().is_some_and(|r| r.contains("no Horizon form")));

    // A block's own item needs no declaration; the other item gets one.
    assert_eq!(feature(&check, "item:content_only:ruby_block").status, CarryStatus::Implied);
    assert_eq!(feature(&check, "item:content_only:ruby").status, CarryStatus::Declared);
    assert_eq!(
        feature(&check, "item:content_only:ruby").declaration.as_deref(),
        Some("data/content_only/horizon/item/ruby.json")
    );

    // A declared block keeps the template it was built on.
    let door = feature(&check, "block:content_only:ruby_door");
    assert_eq!(door.status, CarryStatus::Declared);
    assert_eq!(door.template.as_deref(), Some("minecraft:oak_door"));
    assert!(door.files.iter().all(|f| f.place == carry::FilePlace::Carry));

    // The rest is data files, carried where they were.
    for id in [
        "loot_table:content_only:blocks/ruby_ore",
        "tag:c:block/ores",
        "tag:minecraft:block/mineable/pickaxe",
        "worldgen:content_only:feature/ruby_vein",
        "worldgen:content_only:placed_feature/ruby_vein",
        "recipe:content_only:ruby_smelting",
    ] {
        assert_eq!(feature(&check, id).status, CarryStatus::Carried, "{id}");
    }
}

#[test]
fn every_fixture_is_checked_against_its_porter_output() {
    // (fixture, content features, missing, refused, complete, the porter's verdict)
    let expected = [
        ("content-only", 29, 0, 0, true, "partly"),
        ("content-legacy", 7, 0, 7, false, "no"),
        ("fabric-basic", 10, 0, 0, true, "partly"),
        ("fabric-mixin", 0, 0, 0, true, "no"),
        ("forge-basic", 2, 0, 0, true, "partly"),
        ("neoforge-basic", 2, 0, 0, true, "partly"),
        ("quilt-basic", 1, 0, 0, true, "works"),
    ];
    for (name, features, missing, refused, complete, verdict) in expected {
        let check = check(name);
        assert_eq!(check.totals.features, features, "{name}");
        assert_eq!(check.totals.missing, missing, "{name}");
        assert_eq!(check.totals.refused, refused, "{name}");
        assert_eq!(check.complete, complete, "{name}");
        assert_eq!(
            check.porter.as_ref().map(|p| p.verdict.as_str()),
            Some(verdict),
            "{name}"
        );
    }
}

#[test]
fn a_mod_the_porter_declines_is_not_a_missing_file() {
    let check = check("content-legacy");
    assert_eq!(feature(&check, "block:content_legacy:ruby_block").status, CarryStatus::Refused);
    assert!(check
        .features
        .iter()
        .all(|f| f.reason.as_deref().is_some_and(|r| r.contains("1.20 or older"))));
}

#[test]
fn what_exists_only_in_code_is_recorded() {
    let check = check("neoforge-basic");
    let entity = feature(&check, "block_entity:com/example/neoforge_basic/RubyBlockEntity");
    assert_eq!(entity.kind, FeatureKind::BlockEntity);
    assert_eq!(entity.status, CarryStatus::CodeOnly);
    assert!(entity.files.is_empty());
    assert!(entity.reason.as_deref().is_some_and(|r| r.contains("no file to carry")));
}

#[test]
fn a_file_the_porter_did_not_carry_is_missing() {
    let temp = TempDir::new("missing");
    let porter = temp.path().join("content-only");
    copy_dir(&porter_dir("content-only"), &porter);
    fs::remove_file(porter.join("carry/data/content_only/loot_table/blocks/ruby_ore.json"))
        .expect("remove the file");

    let porter = PorterOutput::read(&porter).expect("read");
    let check = carry::check(&ir("content-only"), &porter);
    assert_eq!(check.totals.missing, 1);
    assert!(!check.complete);
    let missing = feature(&check, "loot_table:content_only:blocks/ruby_ore");
    assert_eq!(missing.status, CarryStatus::Missing);
    assert_eq!(missing.files[0].place, carry::FilePlace::Absent);
}

#[test]
fn neoforge_hints_agree_with_the_porters_events_table() {
    let text = fs::read_to_string(porter_dir("neoforge-basic").with_extension("events.txt"))
        .expect("the events table");
    let rows = carry::parse_events(&text);
    assert_eq!(rows.len(), 6);

    let check = carry::check_events(&ir("neoforge-basic"), &rows);
    assert_eq!(check.agree, 6, "{:?}", check.names);
    assert_eq!((check.differ, check.porter_only, check.not_scanned), (0, 0, 0));

    let row = |name: &str| {
        check
            .names
            .iter()
            .find(|n| n.name == name)
            .unwrap_or_else(|| panic!("no row for {name}"))
    };
    // The old name is answered under the new one, by the rename table.
    let broken = row("BlockEvent.BreakEvent");
    assert_eq!(broken.verdict, EventVerdict::Agree);
    assert_eq!(broken.ir_hooks, ["break_block"]);
    assert_eq!(broken.porter, Some(Answer::Hooked(vec!["break_block".to_owned()])));
    assert_eq!(broken.under.as_deref(), Some("BreakBlockEvent"));
    // The parent event has no hook of its own on either side.
    let interact = row("PlayerInteractEvent");
    assert!(interact.ir_hooks.is_empty());
    assert!(matches!(interact.porter, Some(Answer::Phase(_))));
    // A capability is answered by another part of the mod API.
    let capability = row("Capabilities.ItemHandler.BLOCK");
    assert_eq!(capability.verdict, EventVerdict::Agree);
    assert_eq!(capability.porter, Some(Answer::Api("mod_api::ITEMS".to_owned())));
    // An event with no hook at all.
    assert_eq!(row("RegisterPayloadHandlersEvent").porter, Some(Answer::None));
}

#[test]
fn the_porter_reads_neoforge_names_only() {
    for name in ["fabric-basic", "forge-basic", "quilt-basic", "content-only"] {
        let text = fs::read_to_string(porter_dir(name).with_extension("events.txt"))
            .expect("the events table");
        let rows = carry::parse_events(&text);
        assert!(rows.is_empty(), "{name}: {rows:?}");
        let check = carry::check_events(&ir(name), &rows);
        assert_eq!(check.not_scanned, 0, "{name}: no NeoForge handler in this mod");
    }
}

#[test]
fn the_command_line_checks_a_porter_output() {
    let exe = env!("CARGO_BIN_EXE_java2horizon");
    let temp = TempDir::new("command");
    let out = temp.path().join("run");
    pipeline::run(&pipeline::Options {
        mod_path: fixture("content-only.jar"),
        dep_paths: Vec::new(),
        out_dir: out.clone(),
        cache_dir: None,
        resume: false,
        compact: false,
    })
    .expect("analyze");

    let document = temp.path().join("carry-check.json");
    let status = std::process::Command::new(exe)
        .args([
            "check-carry",
            out.join("ir.json").to_str().unwrap(),
            porter_dir("content-only").to_str().unwrap(),
            "--events",
            porter_dir("content-only").with_extension("events.txt").to_str().unwrap(),
            "--out",
            document.to_str().unwrap(),
        ])
        .output()
        .expect("run java2horizon");
    assert!(status.status.success(), "{}", String::from_utf8_lossy(&status.stderr));
    let text = String::from_utf8_lossy(&status.stdout);
    assert!(text.starts_with("content_only: 29 content features against the porter's result\n"), "{text}");
    assert!(text.contains("missing 0"), "{text}");
    assert!(text.contains("block:content_only:ruby_crate: no template for properties"), "{text}");

    let value: serde_json::Value =
        serde_json::from_slice(&fs::read(&document).expect("read")).expect("json");
    assert_eq!(value["document"], "carry-check");
    assert_eq!(value["carry"]["totals"]["features"], 29);
    assert_eq!(value["carry"]["complete"], true);
    assert_eq!(value["carry"]["features"][0]["status"], "declared");
    assert_eq!(value["events"]["agree"], 0);

    // A file the porter did not carry makes the command fail.
    let porter = temp.path().join("porter");
    copy_dir(&porter_dir("content-only"), &porter);
    fs::remove_file(porter.join("carry/data/content_only/recipe/ruby_smelting.json"))
        .expect("remove the file");
    let status = std::process::Command::new(exe)
        .args([
            "check-carry",
            out.join("ir.json").to_str().unwrap(),
            porter.to_str().unwrap(),
        ])
        .output()
        .expect("run java2horizon");
    assert_eq!(status.status.code(), Some(1));
    let text = String::from_utf8_lossy(&status.stdout);
    assert!(text.contains("missing 1"), "{text}");
    assert!(text.contains("recipe:content_only:ruby_smelting"), "{text}");
    assert!(String::from_utf8_lossy(&status.stderr).contains("1 content features are missing"));

    // A directory that is not a porter output, and a wrong command line.
    let status = std::process::Command::new(exe)
        .args(["check-carry", out.join("ir.json").to_str().unwrap(), "/nonexistent/porter"])
        .output()
        .expect("run java2horizon");
    assert_eq!(status.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&status.stderr).contains("/nonexistent/porter"));

    let status = std::process::Command::new(exe)
        .args(["check-carry", out.join("ir.json").to_str().unwrap()])
        .output()
        .expect("run java2horizon");
    assert_eq!(status.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&status.stderr).contains("usage:"));
}
