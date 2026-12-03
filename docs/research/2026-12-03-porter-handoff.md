# The porter hand-off, 2026-12-03

What the target's porter (`horizon-port-pack`) does, what it writes, and what j2h gives it
and checks. Read from the public mirror `rdbtCVS/horizon` at `8c40222` and from running
the porter on the seven fixture mods.

## What was built

`cargo build --locked -p horizon-port-pack-cli -p horizon-mod-api` succeeds in the
mirror's own workspace. Two things were needed for it:

- The sparse checkout has to include `docs/modpacks`: `crates/horizon-port-pack/src/classify.rs`
  reads `docs/modpacks/atm10-mods.csv` with `include_str!`.
- `horizon-mod-api` cannot be built alone. Its build script runs `horizon_mod_api_gen`
  against the repository root, so it is built as a member of the mirror's workspace.

The hook declarations in `crates/horizon-mod-vocab/src/hooks/*.rs` are parameterless
(`fn name();`) inside `pub trait Hooks`, with a doc comment and
`#[hook(side, contract, out, neoforge, paper, cancellable, host, scope, key, context, version, target, …)]`.
The generator turns them into the typed `Hooks` trait and the event structs of
`horizon-mod-api`. A hook's signature therefore comes from the generated crate, not from
the declaration.

## The porter's commands

```
horizon-port-pack import <pack> <work> | inventory <work> [--offline]
  | fetch <work> [--from <folder>] [<mod id>...] | carry <work> [--resources <prepared>] [<mod id>...]
  | report <work> | check <jar> <out>
  | port <pack> <work> [--from <folder>] [--resources <prepared>]
  | upgrade-datapack <pack> (<out> | --world <world>)
  | events <jar or folder> [--hooks <hook-counterparts.json>]
```

`import`, `inventory`, `fetch`, `carry`, `report` and `port` work on a modpack and a work
directory. `check` works on one jar and is what j2h uses.

## What `check <jar> <out>` writes

| File | What it holds |
| --- | --- |
| `check.json` | `mod_id`, `name`, `version`, `loader`, `license`, `verdict` (`works`, `partly`, `doesn't run`), `summary`, `ports` and `skipped` (one line per kind, a count and a reason), `depends`, `namespaces`, and `code` (`classes`, `features` as counts, `events` as simple names, `examples`). |
| `carry/horizon-mod.toml` | The manifest of the carried content. |
| `carry/assets/<ns>/…` | Blockstates, models, item definitions, textures. |
| `carry/data/<ns>/horizon/{block,item}/*.json` | The block and item declarations, each a vanilla template plus what differs. |
| `carry/data/<ns>/{recipe,loot_table,tags,worldgen}/…` | Data files, upgraded where the porter can. |
| `carry-report.json` | Per-id detail: `copied`, `namespaces`, `outside`, `unreadable`, `recipes_upgraded`, `recipes_kept`, `recipes_unregistered`, `recipes_off`, `loot_tables_upgraded`, `loot_tables_added`, `advancements_upgraded`, `predicates_upgraded`, `worldgen`, `item_definitions_added`, `oracle`, `blocks` (id to vanilla template), `blocks_unknown` (id to reason), `differences`, `items`, `equipment`, `items_unknown`, `convention_tags`, `worldgen_types`, `convention_biome_tags`, `convention_item_tags`. |

`check.json` counts; `carry-report.json` and the `carry/` tree name ids. A check of the
porter's result against the IR reads the latter two.

## The seven fixtures through `check`

| Fixture | Verdict | What it says |
| --- | --- | --- |
| `content-only` | Partly | 10 blocks, 1 item, 3 recipes, 7 loot tables, 2 worldgen files, 17 textures port. Not: 1 block with no vanilla block to copy (`ruby_crate`, left out), 1 recipe of a type Horizon doesn't have (`ruby_custom`). |
| `content-legacy` | Doesn't run | Made for Minecraft 1.20 or older; the porter ports mods made for 1.21 and later. |
| `fabric-basic` | Partly | 2 blocks, 1 item, 1 recipe, 1 loot table, 2 worldgen files, 17 textures port. Not: 1 block with behaviour of its own, 1 item with behaviour of its own, 1 game event it reacts to. |
| `fabric-mixin` | Doesn't run | Everything it does is Java code. 1 Mixin skipped. |
| `forge-basic` | Partly | 1 block, 1 loot table, 17 textures port. Not: 2 game events it reacts to. |
| `neoforge-basic` | Partly | 1 block, 17 textures port. Not: 1 block entity, 3 game events it reacts to. |
| `quilt-basic` | Works | Content only: 1 item, 17 textures port. |

For `content-only` the IR has 29 content features (11 blocks, 2 items, 4 recipes, 7 loot
tables, 3 tags, 2 worldgen) and the porter writes 10 block declarations, 1 item
declaration, 4 recipes, 7 loot tables, 2 worldgen files and 3 tag files. The block item
of a block is implied by the block declaration, so 11 blocks and 2 items become 10 + 1
declarations plus one block left out.

## `events <jar or folder> [--hooks <hook-counterparts.json>]`

The porter's own answer to "which hooks does this mod's code need". It reads the jar's
class files and finds the NeoForge events the mod listens to and the NeoForge
capabilities it reads, then looks each name up in a catalog.

- **What it recognizes**: `@SubscribeEvent` methods, method references and lambdas that
  take one event, where the event is a class under `net/neoforged/` whose outermost name
  ends in `Event`; and fields of `net/neoforged/neoforge/capabilities/Capabilities$…`.
  Forge (`net/minecraftforge`), Fabric and Quilt listeners are not seen.
- **The catalog**: `{"hooks":[{"name":"break_block","neoforge":"BreakBlockEvent"}, …]}`,
  819 entries, generated by `horizon_mod_api_gen::neoforge_catalog` from the hook
  declarations and compiled into the porter. `--hooks` replaces it with another file of
  the same shape.
- **The answers**: `Hooked` (the hooks the name is the counterpart of), `Phase` (the
  hooks of another phase or of the events nested in it), `Noted` (hooks whose `none (…)`
  label mentions it), `Data` (a registry or component took its place), `Api` (another part
  of the mod API, such as a `Registrar` method or a capability key), `Loading` (the load
  phases do its work), `Unhooked` (no hook and none to add), `Missing`.
- **Its own tables**: 22 renames of NeoForge names changed after 1.21.1, 1 helper type,
  1 parent event, 5 events made data, 15 names answered elsewhere in the mod API, 6
  mod-loading events, 4 events that need no hook.

On the fixtures:

| Fixture | Names found | Answers |
| --- | --- | --- |
| `neoforge-basic` | 6 | `ServerTickEvent.Post` → `server_tick`; `RegisterCommandsEvent` → `register_commands`; `BlockEvent.BreakEvent` → `break_block` (as `BreakBlockEvent`); `PlayerInteractEvent` → the hooks of its inner events; `Capabilities.ItemHandler.BLOCK` → `mod_api::ITEMS`; `RegisterPayloadHandlersEvent` → none. |
| `forge-basic`, `fabric-basic`, `quilt-basic` | 0 | The class reader looks for NeoForge names only. |

## The hand-off

| Step | Who | What |
| --- | --- | --- |
| 1 | j2h `analyze <jar> --dep … --out <dir>` | `ir.json`: every feature, with `hook_hints` for event handlers and overridden methods. |
| 2 | porter `check <jar> <out>` | `check.json`, `carry/`, `carry-report.json`: the content it carried and what it left out. |
| 3 | `java2horizon check-carry <ir.json> <porter out> [--events <file>]` | Compare: each content feature of the IR against the `carry/` tree and `carry-report.json`; each NeoForge event's hints against the porter's `events` answer. Report the differences per feature. |

j2h does not run the porter inside `analyze`, and does not copy or upgrade assets and
data itself. The porter is a separate program; j2h's part is to say what should be there
and to check that it is.

What j2h has that the porter does not:

- **All four loaders.** `events` reads NeoForge names only. `check` counts Forge and
  Fabric events (`net/neoforged/neoforge/event/`, `net/minecraftforge/event/`,
  `net/fabricmc/fabric/api/event/`, `net/fabricmc/fabric/api/entity/event/`) but only as
  counts.
- **What a handler does**: its inputs, outputs, state changes, side effects, and whether
  it cancels the event or replaces its result.

What the porter has that j2h does not: the carry and upgrade of assets and data, and the
answers outside the hook catalog (its `Data`, `Api`, `Loading` and `Unhooked` tables).
j2h's hints and the porter's `events` answer agree on the NeoForge names both cover,
because j2h's rename table is the porter's.

## The SDK

The SDK is the crate a converted mod is compiled against, and the tool that fetches it.
The public documentation (`playhorizon.dev/docs/make-a-mod`, `/docs/mod-code`) and the
mirror's `crates/cargo-horizon-mod` agree on the route.

- **The tool.** `cargo install --locked --git https://github.com/horizon-rust/horizon
  cargo-horizon-mod`. Its subcommands include `new`, `check`, `build`, `hooks <text>`,
  `fits` and `update`. The mirror has the same crate at `crates/cargo-horizon-mod`.
- **Where the SDK comes from.** The release `sdk-<full commit sha>` of
  `horizon-rust/horizon`, at
  `https://github.com/horizon-rust/horizon/releases/download/sdk-<build id>/<file>`.
  `cargo horizon-mod new … --template native` pins the current Nightly's build (or
  `--horizon <build>`) and fetches that build's SDK into `.horizon/sdk/`. After a fresh
  clone `cargo horizon-mod check` fetches it again. `.horizon/` is never committed or
  packed.
- **What is in it.** `sdk.json` (the index: the build, the game version, the Rust
  version, the content API version, the surface's hash and its change against the
  previous SDK, and every asset with its hash, size, kind and codec), `surface.json` (the
  build's API surface), `api-source.tar.xz` (the generated `horizon-mod-api` sources,
  unpacked to `.horizon/sdk/api/crates/horizon-mod-api`), the build data, compiled host
  slices, `SHA256SUMS` and its signature.
- **What is checked on download.** `SHA256SUMS` carries Horizon's signature for the tag
  `sdk-<build id>`; `sdk.json` is the file those sums list and names that build; every
  other file has the size and hash `sdk.json` gives. A mirror is checked the same way.
- **A mirror.** `HORIZON_SDK_BASE` replaces the releases' base: `<base>/sdk-<build id>/<file>`,
  as a URL or a local folder. A URL base other than the official one cannot list
  releases, so the pin has to be the full sha.
- **What the tool gives j2h once an SDK is pinned.** `cargo horizon-mod hooks <text>`
  searches the pinned build's hooks offline, by name, by description and by their
  NeoForge, Fabric and Paper names; `surface.json` is the contract to check a hint
  against; the unpacked `horizon-mod-api` is what a generated crate is compiled against.

What this sandbox could reach (2026-12-03):

- `github.com/horizon-rust/horizon` answers 404 for the repository, for its release feed
  and for the releases API. Neither the tool's git source nor any `sdk-*` release can be
  fetched from it. `playhorizon.dev/docs/api` loads but says the same: the page "couldn't
  be loaded from GitHub".
- The mirror has releases (`v2026.10.12` to `v2026.10.14`, launcher tags) and no `sdk-*`
  tag. Its tree has the tool's source, the `sdk publish` workflow and the SDK's format
  (`crates/horizon-mod-package/src/sdk.rs`), but no `sdk.json` and no `surface.json`.

So no signed SDK has been fetched, and nothing has been compiled against one. What is
needed: a `HORIZON_SDK_BASE` (a mirror URL or a folder), or access to the official
repository's releases.

## Phase 3: what the first comparison showed

`check` on `content-only` read against the IR's 29 content features (by hand,
2026-12-03):

| IR | In `carry/` | Not ported |
| --- | --- | --- |
| 11 blocks | 10 declarations under `data/content_only/horizon/block/` | `ruby_crate`: `blocks_unknown` gives "no template for properties [facing, locked, open, powered, waterlogged]" |
| 2 items | 1 declaration (`ruby`) under `data/content_only/horizon/item/` | `ruby_block` needs none: a block gets a block item of its own id |
| 4 recipes | 4 files under `data/content_only/recipe/` | `ruby_custom` is kept as it is: its type `content_only:infusion` is one Horizon doesn't have |
| 7 loot tables, 3 tags, 2 worldgen | all present | none |

`check.json`'s `skipped` lines are counts and reasons, not ids. The ids come from
`carry-report.json`: `check.rs` writes "1 block with no vanilla block to copy (left
out)" from `blocks_unknown` and "1 recipe of a type Horizon doesn't have" from
`recipes_kept`. So the recipe the earlier note could not name is `ruby_custom.json`. All
four recipe files are in `carry/`: three are upgraded, and the one that is kept is the
one with no Horizon type.

`java2horizon check-carry <ir.json> <porter output dir> [--events <file>] [--out <file>]`
does this comparison. It reads `carry/` and `carry-report.json` for ids, and `check.json`
for the porter's verdict and summary. On the seven fixtures:

| Fixture | Result |
| --- | --- |
| `content-only` | 15 carried, 11 declared, 1 implied, 1 kept, 1 left out, none missing |
| `fabric-basic` | 7 carried, 3 declared |
| `forge-basic` | 1 carried, 1 declared |
| `neoforge-basic` | 1 declared, 1 only in code (the block entity) |
| `quilt-basic` | 1 declared |
| `content-legacy` | 7 not carried: the porter declined the mod |
| `fabric-mixin` | no content feature |

With `--events`, the porter's table for `neoforge-basic` agrees with the IR's hints on
all six names, including `BlockEvent.BreakEvent` under its new name and
`PlayerInteractEvent`, which has no hook of its own on either side. For the other
fixtures the porter scans no name, and the IR has no NeoForge handler to compare.
