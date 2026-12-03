# Architecture

## Data flow

```
mod jar ─┐
         ├─ archive ── metadata ─┐
dep jars ┘                      ├─ intake ── analysis ── features ── JavaHorizonIR
         └─ class files ────────┘                │              │
                                                 │              └─ ir.json
                                                 ├─ analysis.json
                                                 └─ report.json

ir.json ───────┐
               ├─ carry ── carry-check.json
porter output ─┘
```

1. **archive** opens a jar under limits and refuses unsafe paths. Nothing is written to
   disk.
2. **metadata** reads the loader descriptors and the manifest.
3. **intake** makes one pass over the entries and sorts them into classes and resources,
   classifying each resource by kind and namespace.
4. **analysis** parses every class, interprets each method's operand stack abstractly, and
   applies rules to derive facts: registrations, events, mixins, overrides, API use, the
   call graph, uncertainties.
5. **features** turns the facts and the resources into IR features and links them.
6. The **pipeline** writes the documents, and decides per stage whether it can reuse what
   an earlier run left behind.
7. **carry** reads a porter output directory (`carry/`, `carry-report.json`, `check.json`)
   against an IR: where each content feature's files went, which declarations the porter
   wrote, what it left out and why, and how the IR's hook hints compare with the table
   `horizon-port-pack events` prints.

## Modules (`crates/j2h-core`)

| Module | Responsibility |
| --- | --- |
| `archive` | Zip reading under ceilings; path safety; SHA-256 of files and bytes. |
| `metadata` | `ModMetadata` and the parsers for Fabric, Quilt, NeoForge, Forge, `MANIFEST.MF`, `mcmod.info`. |
| `classfile` | The JVM class file format: constant pool, annotations, instructions, method descriptors. |
| `stackty` | An abstract interpreter over one method's operand stack and locals. |
| `analysis` | The rules. Every fact records its evidence and a confidence. |
| `intake` | `LoadedMod`: metadata, class bytes, resource inventory. |
| `ir` | The `JavaHorizonIR` types, their JSON form, and version checking. |
| `features` | Builds the IR from intake and analysis. |
| `hooks` | The official Horizon hook catalog, generated from the target's sources: Java events and vanilla methods to hook names. |
| `loader_events` | Hand-written mappings for the loader events the catalog does not declare: Fabric and Quilt callbacks, and NeoForge events renamed after 1.21.1. |
| `carry` | The porter's result against the IR: one status per content feature, the declarations nothing explains, and the hook hints against the porter's `events` table. |

### `stackty`: what the analyzer knows about a value

The interpreter runs once over a method's instructions and gives each call site its
receiver and arguments as one of:

| Value | Meaning |
| --- | --- |
| `Type(class)` | An object of that class: a `new`, or a value whose type is known. |
| `Str(text)` | A string constant, or a string built by concatenation of constants. |
| `Num` | A number, without its value. |
| `StaticField { field, field_type }` | The value read from a static field, with the field's declared type. |
| `Null`, `Unknown` | Nothing is known. |

This is what lets a rule say "`Registry.register(Registries.BLOCK, id, value)` registered
the value of `ExampleMod.RUBY_BLOCK`", or "`addListener(this::onInteract)` listens for
`PlayerInteractEvent`": the event is the first parameter of the functional interface
method named by the lambda's bootstrap method.

The interpreter is single-pass and linear. Branches are followed as written, without
merging states; loops are not unrolled. It never guesses: a value it cannot type stays
`Unknown` and the rule records an uncertainty.

### `analysis`: facts

- `ClassFacts`: Java version, side, superclass, game kind, game interfaces, mod id, entry
  points, overrides, and per-method `MethodFacts`.
- `MethodFacts`: instructions, calls (with receiver and arguments from `stackty`), field
  reads and writes, dynamic call sites, annotations, `new` sites, exceptions.
- `Analysis`: events, mixins, registrations, API uses by category, call graph, class
  dependencies, API usage per root, unresolved classes, uncertainties.

Two passes refine the facts after the classes are read:

- `link_registration_values` traces a registered value back to the static field it was
  read from, or into the supplier lambda, to name the class that was registered.
- `resolve_listeners` reads the body of each listener that was passed as a method
  reference or lambda, to see whether it cancels the event or replaces its result.

`Analysis::reindex` rebuilds the class index, which is not serialized. A report read back
from JSON has to call it before the IR builder uses the analysis.

## The IR

`JavaHorizonIr` is the contract between the analysis half and the conversion half. It is
versioned (`ir_version`, currently 2); `from_json` refuses a version it does not know.

Each `Feature` is one thing the mod adds or does:

| Field | Meaning |
| --- | --- |
| `id` | `<kind>:<name>`, e.g. `block:fabric_basic:ruby_ore`. |
| `kind`, `category` | What it is, and which part of the game it belongs to. |
| `source` | Where it came from: file, class, member, line. |
| `depends_on` | Other features it needs. |
| `inputs`, `outputs` | What it reads and what it produces. |
| `state_mutations`, `side_effects`, `events` | What it changes, calls and listens for. |
| `side` | Client, server, both or unknown. |
| `proposed_route` | `content`, `hooks`, `native` or `gap`. |
| `required_capabilities` | What it needs the target to be able to do, with the Java API it used and hook hints: a hook name, whether the name came from the official catalog or a hand-written table, and what the mapping rests on. |
| `conversion`, `tests` | Progress of the conversion and of its tests. `pending` and `not_run` until a later stage changes them. |
| `confidence`, `evidence` | How sure the analyzer is, and why it believes it. |

Features come from six places, in this order:

1. **Resources**: a blockstate file is a block, a recipe is a recipe, and so on.
2. **Registrations**: a registered id is the feature; the class that implements it is its
   source. Registrations that name an id are processed first, so a class that is both
   registered and instantiated is not counted twice.
3. **Game classes** no registration named: a block entity the game creates, a renderer.
4. **Behaviour**: each method that replaces a game method is a feature of the thing it
   belongs to.
5. **Event handlers, mixins, API uses and entry points.**

Then features are linked:

- **By call**: a feature depends on the features whose methods its own methods call.
  Lambdas and method references are not calls — the game calls them later — so those
  edges are not followed. Features implemented in the same method are siblings, not
  dependencies of each other.
- **By reference**: a recipe depends on the items and blocks it names; a tag on its
  members; a placed feature on the feature it places.
- **By ownership**: an entry point depends on everything its class sets up.

## Stages, resume and cache (`crates/java2horizon`)

A run has two stages that cost time: the analysis and the building of the IR. Both are
pure functions of the mod jar, the dependency jars and the version of the tool, so a run
is keyed by a **fingerprint**: the SHA-256 of the tool version, the IR version, the report
version, the mod's hash and the sorted hashes of its dependencies.

- `run.json` records the fingerprint and the hash of each document written.
- `--resume` reuses a stage whose document in the output directory still matches the
  hash recorded for the same fingerprint. A damaged document is rebuilt; a new analysis
  makes the IR stale, so the IR is rebuilt with it.
- `--cache <dir>` keeps whole runs by fingerprint and serves a fresh output directory
  from them. `run.json` is written last, so an interrupted entry is not a hit.

Nothing on disk is trusted. A document is used only if its hash matches what `run.json`
recorded, and the IR is read through `from_json`, which refuses an unknown version. A
document edited to match its recorded hash is still rejected if its contents are not
valid for this build.

Documents are written through a temporary file and renamed, so a reader never sees half
of one.

## Safety

A jar is attacker-controlled input: entry names can try to escape an extraction root,
declared sizes can lie, and a few kilobytes can inflate without end. `archive::Limits`
applies to every jar opened:

| Limit | Value |
| --- | --- |
| Entries | 65,536 |
| One entry | 16 MiB |
| All entries read | 512 MiB |
| Text read as a string | 16 MiB |

Unsafe paths are recorded in `refused_paths` and never read. The limits mirror the ones
Horizon documents for a content mod's files, so a mod that fits j2h's intake also fits
the target package format. The hostile-archive tests (`tests/hostile.rs`) cover zip
bombs, path escapes, lying sizes, duplicate names, non-UTF-8 names, and jars with no or
broken metadata.

## Determinism

The same inputs give the same bytes. Collections are ordered (`BTreeMap`, `BTreeSet`),
class and resource lists are sorted by path, and no clock, locale or environment variable
enters a result. A fixture test asserts that two analyses of every fixture serialize
identically.

## Tests

| Suite | What it covers |
| --- | --- |
| `j2h-core` unit tests | Archive limits, metadata parsers, class file parsing, the stack interpreter, the IR, the analyzer's rules. |
| `tests/fixtures.rs` | Seven real mod jars built from source: metadata, inventory, classes, events, registrations, mixins, IR consistency and JSON round trips. |
| `tests/hostile.rs` | Hand-built archives that try to break intake. |
| `tests/cli.rs` | The documents of a run, resume, damaged documents, changed inputs, the cache, and the command line. |
| `tests/carry.rs` | The porter's real output on the seven fixtures (`tests/fixtures/porter`), checked against the IR, and `check-carry` on the command line. |
