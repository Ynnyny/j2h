# Compatibility matrix

How what a Java mod does maps onto a Horizon mod, as far as the IR describes it today.
The routes are the IR builder's proposals. None of them has been checked against a real
SDK: see [the target landscape](research/2026-12-03-target-landscape.md).

## Routes

| Route | Meaning |
| --- | --- |
| `content` | Data and assets only. No code runs. |
| `hooks` | Code, written against the target's mod API. |
| `native` | Code that needs access the mod API does not give. |
| `gap` | No route is known. A person has to decide. |

## What the target documents say

These are the facts the conversion stages are designed around. The first table comes
from the Horizon documentation read on 2026-12-02 and was written for the API as it was
before the mod API merged; it is not re-verified. The second table was read on 2026-12-03
from a public mod built against the official API.

| Fact | Value |
| --- | --- |
| Target game | Minecraft Java Edition 26.3 |
| Mod API | `0.2`, experimental |
| Package | `.hmod`, a flat zip, validated by `cargo horizon-mod check` |
| Block and item definitions | `data/<id>/horizon/block` and `data/<id>/horizon/item`, a vanilla `template` plus overrides |
| Code mods | A Rust crate with one `impl Hooks` marked `#[mod_api::horizon_mod]`, using `ServerHost` and `ClientHost` |
| Mod tool | `cargo install --locked --git https://github.com/horizon-rust/horizon cargo-horizon-mod` |
| Finding hooks | `cargo horizon-mod hooks`, against the pinned SDK |
| Java code and Mixins | Do not run. Only data and assets carry over. |
| Mod id | `[a-z0-9_]{1,64}` |
| Package limits | 65,536 files, 16 MiB each, 512 MiB in all |

## Verified against the official API

Read from `mod-horizon` in `Solenopsisbot/decaf`, pinned to the Nightly of 2026-11-20.
Details and the list of hook names are in
[the official mod API note](research/2026-12-03-official-mod-api.md).

| Fact | Value |
| --- | --- |
| Crate | `horizon-mod-api`, library name `mod_api` |
| SDK | fetched into `.horizon/sdk/` by `cargo horizon-mod`; a release `sdk-<commit>` per Nightly; any other source is refused. Not reachable from the build sandbox: the repository answers 404 and the mirror publishes none |
| Manifest | `horizon-mod.toml`: `id`, `name`, `version`, `description`, `authors`, `api = "0.2"`, `side`, `capabilities`, and `[native]` with `game`, `horizon` (commit) and `mixins` (revision) |
| Hooks | one `impl Hooks` with methods such as `blocks`, `items`, `register_commands`, `server_tick`, `player_logged_in` |
| Events | passed as `&mut` |
| Tests | the crate has a `testing` feature with a fake server host |

The official hook catalog was read from a public mirror of the repository at commit
`8c40222` (2026-11-30): 819 hooks, of which 549 name a NeoForge event, a Fabric
callback or a vanilla method. `crates/j2h-core/src/hooks.rs` holds that table, and a
feature's `hook_hints` are the official hook names. The catalog from Phase 1 described
a fork's native hooks and does not apply to this API.

## Java construct to route

| The mod has | IR kind | Route | What a conversion needs |
| --- | --- | --- | --- |
| A blockstate, model, texture, language file, sound | `block`, `item`, `other` | `content` | Copy the assets; write the block or item definition. |
| A recipe, loot table, tag, advancement, worldgen file, structure | same names | `content` | Copy, with the 1.21 to 26.3 data upgrades the target expects. |
| A block or item registered in code | `block`, `item` | `content` | The definition above, plus the properties the constructor set (hardness, sound, …). |
| A block entity, entity, menu, screen or renderer class the game instantiates | `block_entity`, `entity`, `menu`, `screen`, `renderer` | `hooks` | Hooks for its lifecycle and its methods. |
| A method that replaces a game method (`Block.use`, `Item.use`, …) | `behaviour` | `hooks` | The hook that corresponds to the method. |
| An event handler | `event_handler` | `hooks` | The hook that corresponds to the event, and its cancellation or result semantics when the handler changes the outcome. |
| A command | `command` | `hooks` | The target's command API. |
| Networking: payload types and handlers | `network` | `hooks` | The target's networking API. |
| Capabilities, attachments, config | `capability`, `attachment`, `config` | `hooks` | The target's equivalents. |
| An entry point | `entry_point` | `hooks` | The mod's setup code, rewritten. |
| A Mixin | `mixin` | `native` | A decision per handler: a hook that does the same, or native access. |
| Reflection | `reflection` | `gap` | A person. |

A feature's `required_capabilities` says what it needs in the mod's own terms — for
example `event.servertickevent.post`, "run code when ServerTickEvent$Post fires", Java
API `net/neoforged/neoforge/event/tick/ServerTickEvent$Post`, hook hint `server_tick`.
Where neither the catalog nor the hand-written tables declare a hook, the hints are
empty and the feature's evidence says so.

## Hook hints

Since IR version 2, `hook_hints` is a list of `{ hook, origin, via }`. `origin` is
`official-catalog` or `hand-written`; `via` is the NeoForge event, the
`vanilla:<method>` or the renamed event the mapping rests on. A hint is never a guess:
an empty list is left out of the JSON, and the feature's evidence says why.

| Source | What it covers |
| --- | --- |
| `hooks.rs` (generated) | The official catalog: 819 hook names, 549 of which name a NeoForge event, a Fabric constant or a vanilla method. |
| `loader_events.rs` (hand-written) | 162 Fabric callbacks the catalog does not declare, and 18 NeoForge events renamed after 1.21.1 (the porter's table). |

The Fabric table was read from the Fabric API at `93c2466` (API 0.168.1 for Minecraft
26.4-rc-1); `docs/research/fabric-api-93c2466-events.txt` is the extract a test checks
it against. Each entry says how well it fits: `exact` is the same moment for the same
objects, `close` is the same moment with a difference the entry names — the hook is
asked for the mod's own objects only, on one side only, or answers with more or less
than the callback.

Quilt's standard libraries could not be read, so a Quilt class is matched by its simple
names alone and its evidence says so. A Quilt mod that uses the Fabric API through
Quilt's port of it is read as Fabric.

Fabric callbacks with no Horizon hook, as of that catalog: `AdvancementEvents` (all
three), `EntityElytraEvents` (both), `EntitySleepEvents.ALLOW_BED`,
`MODIFY_SLEEPING_DIRECTION` and `SET_BED_OCCUPATION_STATE`,
`ServerEntityLevelChangeEvents.AFTER_ENTITY_CHANGE_LEVEL`,
`ServerChunkEvents.FULL_CHUNK_STATUS_CHANGE`, `ServerLifecycleEvents.START_DATA_PACK_RELOAD`
and `END_DATA_PACK_RELOAD`, `PlayerBlockBreakEvents.CANCELED`,
`ClientPlayerBlockBreakEvents.AFTER`, `EnchantmentEvents` (all three),
`DimensionEvents.MODIFY_ATTRIBUTES`, `BlockTransformerEvents.MODIFY`, `PermissionEvents`
(both), `ClientLifecycleEvents.CLIENT_STARTED`, `ClientEntityEvents` (both), the nine
title and subtitle events of `ClientReceiveMessageEvents`, the `INIT` events of the
play connections, the configuration and login connection events, the four channel
events, the three registry callbacks, `FabricDefaultAttributeRegistry.MODIFY`,
`ParticleRenderEvents.ALLOW_TERRAIN_PARTICLE_TINT`,
`LivingEntityFeatureRenderEvents.ALLOW_CAPE_RENDER`, `InvalidateRenderStateCallback`,
`LootTableEvents.ALL_LOADED`, `ClientHotbarScrollEvents.AFTER`, and
`ScreenEvents.beforeTick` and `afterTick`.

## Hand-off to the porter

The porter carries assets and data over; j2h says what should be there and checks the
result. Details and the porter's own output on the fixtures are in
[the porter hand-off note](research/2026-12-03-porter-handoff.md).

| Step | Who | What |
| --- | --- | --- |
| 1 | j2h `analyze` | `ir.json`, with hook hints for every event handler and overridden method. |
| 2 | porter `check <jar> <out>` | `check.json`, `carry/` and `carry-report.json`. |
| 3 | `java2horizon check-carry` | Each content feature against the `carry/` tree and `carry-report.json`; each NeoForge event's hints against the porter's `events` answer. |

## Ids

| Loader | Id rule |
| --- | --- |
| Horizon | `[a-z0-9_]{1,64}` |
| Fabric | lowercase letters, digits, `-` and `_` |
| Forge | `^[a-z][a-z0-9_]{1,63}$` |
| NeoForge | 2 to 64 characters of lowercase letters, digits and `_` |

A Fabric id with a hyphen is a valid Fabric id and an invalid Horizon id. The IR keeps
the id the mod uses; renaming is a later stage, and a rename has to reach every reference
to the id in data files and in code.

## Versions

The IR records the Minecraft version the mod declares and the Java version its classes
were compiled for. It does not refuse a jar by version. The target's own porter is said
to accept 1.21 and later only; that is unverified.

## What is not portable

- **Java code.** Nothing written in Java runs on the target. Every `hooks` and `native`
  feature is a rewrite.
- **Mixins.** They patch Java methods that do not exist on the target.
- **Reflection and dynamic class loading.** There is no equivalent.
- **Loader-specific state.** Loader APIs are different on the target; a mod that depends
  on loader internals needs its logic re-expressed.
- **Anything that is not in the jar.** Behaviour that comes from a library the mod depends
  on is only seen if that library is given as a dependency jar.

## Related work to not duplicate

- **The target's porter** already reads mod jars, detects the loader, carries assets and
  data over and upgrades 1.21 data to 26.3. By decision, j2h hands this step to the
  porter and checks its result against the IR. What j2h adds is the part a porter does
  not do: what the *code* does, as features with inputs, state changes and required
  capabilities.
- **A JVM-free interpreter** for Java mod jars exists as a separate project. It runs the
  original bytecode instead of converting it. j2h's premise is different: produce a native
  mod with no Java at all.
