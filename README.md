# j2h — Java2Horizon

A static analyzer for Minecraft Java mods. It reads a mod jar (Fabric, Quilt, NeoForge,
Forge), works out what the mod *does* — what it registers, what it does when an event
fires, what it changes in the game — and writes that down as a versioned intermediate
representation, `JavaHorizonIR`. Later stages turn that IR into a Horizon mod.

Nothing is executed, nothing is extracted to disk, and no Java runtime is needed: the
analyzer reads class files and resources directly, under size and path limits.

**Status: the analysis half is done, and the porter check.** The analyzer, the IR and
the command line are implemented and tested (phases 1 and 2 of the
[plan](docs/IMPLEMENTATION_PLAN.md)), and `check-carry` checks what Horizon's porter
carried against the IR (phase 3). There is no conversion yet: `analyze` describes a mod,
it does not port one.

j2h converts for the official Horizon mod API, and hands assets and data to Horizon's own
porter. See [the state of the target platform](docs/research/2026-12-03-target-landscape.md)
for why, and [the porter hand-off](docs/research/2026-12-03-porter-handoff.md) for what
the porter does and what j2h checks. No SDK could be fetched in the sandbox this was
built in, so nothing has been built against a pinned SDK yet; the route to one is in the
porter hand-off note.

## Build and test

Needs Rust 1.95 or newer. No JDK is needed: the fixture jars are committed.

```sh
cargo test --workspace
```

The fixture jars are rebuilt from Java sources with `fixtures/build.sh` (needs `javac`
and `zip`) only when a fixture changes.

## Use

```sh
# What is in this mod?
java2horizon inspect path/to/mod.jar path/to/fabric-api.jar

# Write report.json, ir.json and analysis.json for it.
java2horizon analyze path/to/mod.jar --dep path/to/fabric-api.jar --out out/mod

# Keep runs by input fingerprint, and reuse the stages of an earlier run.
java2horizon analyze path/to/mod.jar --dep path/to/fabric-api.jar \
    --out out/mod --cache .j2h-cache --resume

# Check what Horizon's porter carried against the IR.
horizon-port-pack check path/to/mod.jar out/porter
horizon-port-pack events path/to/mod.jar > out/porter-events.txt
java2horizon check-carry out/mod/ir.json out/porter \
    --events out/porter-events.txt --out out/mod/carry-check.json
```

`check-carry` reads the porter's `carry/` tree and `carry-report.json` and says, for every
content feature of the IR, whether the porter carried it, declared it, left it out with a
reason, or missed it. With `--events` it also compares the IR's hook hints for NeoForge
events with the porter's own answers. It exits 1 when a feature is missing or an answer
differs.

Dependency jars are the loader APIs the mod compiles against. They are read only to
resolve what the mod's own bytecode leaves out, such as the type argument of an
`Event<T>`.

| Document | What it holds |
| --- | --- |
| `report.json` | The short report: source hashes, loader metadata, resource counts, events, mixins, registrations, uncertainties, totals. |
| `ir.json` | The `JavaHorizonIR`: one feature per thing the mod adds or does, with its inputs, outputs, state changes, dependencies, proposed conversion route and required capabilities. |
| `analysis.json` | Every fact the bytecode analyzer derived, per class and per method. |
| `run.json` | The input fingerprint and the hash of each document, so a later run can reuse what is still valid. |
| `carry-check.json` | What `check-carry --out` writes: the porter's verdict, every content feature's status, and the comparison of hook hints with the porter's `events` table. |

## What it finds

- **Loader metadata**: Fabric, Quilt, NeoForge and Forge descriptors, the manifest and
  legacy `mcmod.info`, with their dependencies, entry points, mixin configs, nested jars,
  access wideners and access transformers.
- **Registrations**: `Registry.register`, `DeferredRegister` and its entries, and the
  `new` of any class that extends a game block, item, block entity and so on — with the
  registry, the id and the class that was registered.
- **Events**: `@SubscribeEvent`, `addListener`, Fabric and Quilt `Event.register` and
  static callback registration, each with the event type, the listener method, and whether
  the listener cancels the event or replaces its result.
- **Mixins**: targets, every handler kind, injection points, cancellable handlers, shadows,
  the configs that apply them and the refmaps they name.
- **Behaviour**: methods that replace game methods, API use by category (networking,
  commands, capabilities, attachments, config, reflection), the call graph, and the
  resources (models, textures, recipes, loot tables, tags, worldgen, structures) with the
  references between them.

Every fact carries the evidence it was derived from and a confidence. What the analyzer
cannot read is recorded as an uncertainty rather than guessed.

Event handlers and overridden methods carry Horizon hook hints: a hook name, whether it
came from the official catalog (a table generated by `tools/import_horizon_hooks.py`) or
from a hand-written mapping, and what the mapping rests on. The hand-written table
(`crates/j2h-core/src/loader_events.rs`) covers the Fabric and Quilt callbacks and the
renamed NeoForge events the catalog does not declare. An event neither covers gets no
hint and is reported as such.

## Layout

| Path | What it is |
| --- | --- |
| `crates/j2h-core` | The library: archive, metadata, class file, stack interpreter, analysis, intake, IR, IR builder, the check of the porter's result. |
| `crates/java2horizon` | The command line: pipeline with resume and cache, JSON report, text rendering. |
| `crates/java2horizon/tests` | Fixture tests over real jars, hostile-archive tests, pipeline tests, and the porter's own output on the fixtures. |
| `fixtures` | Java sources of the fixture mods and of the compile-only API stubs they are built against. |
| `docs` | [Architecture](docs/ARCHITECTURE.md), [feature matrix](docs/FEATURE_MATRIX.md), [compatibility matrix](docs/COMPATIBILITY_MATRIX.md), [implementation plan](docs/IMPLEMENTATION_PLAN.md), [research notes](docs/research). |

## Limits

- A mod that is still obfuscated (intermediary or SRG names) is read as far as its names
  allow; remap it first.
- Classes in nested jars are inventoried, not analyzed.
- The analyzer follows one method's operand stack and one step back from a call. It does
  not do inter-procedural data flow; reflection is reported as a gap.
- Mixin injection points are recorded as written, not resolved to game instructions.
- Access wideners and access transformers are recorded, not applied.
- The hand-written Fabric table was read from one Fabric API commit (`93c2466`). Quilt's
  own libraries could not be read, so Quilt classes are matched by their names alone.

## Licence

MIT OR Apache-2.0.
