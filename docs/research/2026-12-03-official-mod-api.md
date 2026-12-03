# The official Horizon mod API, 2026-12-03

What could be read about the official API from this sandbox, and what could not. This
replaces the hook catalog read during Phase 1, which came from a fork that has stopped.

## Decisions taken on 2026-12-03

- **Target**: the official Horizon mod API (`horizon-rust/horizon`).
- **Assets and data**: the target's own porter carries them over. j2h does not copy
  assets or upgrade data files.
- **Push**: with a token the owner provides in the environment.

## What was read

| Source | State |
| --- | --- |
| `Solenopsisbot/decaf`, `mod-horizon/`, HEAD `a045115` | Public, MIT. A native mod built against the official API and pinned to the Nightly of 2026-11-20. The only public code seen that uses the official API. |
| `horizon-rust/horizon` | Not readable from the sandbox: the API answers "Not Found" and git asks for credentials. |
| `rdbtCVS/horizon`, commit `8c40222` | A public mirror, readable. Its HEAD is from 2026-11-30 and has the mod API crates and the modding book. Everything below about the catalog was read from it. |
| `horizon-rust/horizon-mods` | Not readable: git asks for credentials. |
| `rdbtCVS/horizon-mods` | A public mirror of the mod registry, readable. It has releases of official mods (`salvage-1.0.0`, `modmenu-1.1.2`, …). Not read yet. |
| `arismoko/horizon` | The fork read in Phase 1. Its author says development has stopped. |
| `Solenopsisbot/horizon` | Public, but its HEAD is from 2026-11-01, before the mod API merged. It has the older native-hooks API (`native-hooks.json`, `docs/native-hooks-neoforge.md`), not `mod_api`. |

## Manifest (verified)

From `mod-horizon/horizon-mod.toml`, a manifest the official parser accepts:

```toml
id = "horizon_java"
name = "Horizon Java"
version = "0.1.0"
description = "..."
authors = []
api = "0.2"
side = "both"
capabilities = ["registries"]

[native]
game = "26.3"
horizon = "0a875da91dbb0fdcb7ba8c42c11341aa229af51a"
mixins = "e59da9094f0c2fdda6c627fe9eff22dec6a906f0"
```

An empty `capabilities` list is rejected; a behavioural mod has no spelling of its own
yet and has to declare `["registries"]`.

## Crate and SDK (verified)

- The crate is `horizon-mod-api`; its library name is `mod_api`.
- It is used as `horizon-mod-api = { path = ".horizon/sdk/api/crates/horizon-mod-api" }`.
  The SDK is fetched into `.horizon/sdk/` by `cargo horizon-mod` (`check`, `build`,
  `run`). Any other form, git or version, is refused with `E_SDK_SOURCE`.
- An SDK is published as a release `sdk-<commit>`, one per Nightly. A mod can only pin a
  build that has one; `cargo horizon-mod update` moves the pin. The mod read here is
  pinned to the Nightly of 2026-11-20, so a post-merge SDK exists.
- The tool is installed with `cargo install --locked --git
  https://github.com/horizon-rust/horizon cargo-horizon-mod`. `cargo horizon-mod new`
  fetches the pinned build's SDK; `cargo horizon-mod check` fetches it again after a
  fresh clone; `cargo horizon-mod hooks <text>` searches the pinned build's hooks offline.
- No SDK could be fetched from this sandbox, and `horizon-mod-api` was built from the
  mirror instead. The route, the files and what is reachable here are in
  [the porter hand-off note](2026-12-03-porter-handoff.md).
- The crate has a `testing` feature with an in-process fake server host.

## Hooks seen (verified names, partial list)

One `impl Hooks for <Type>` holds the hook methods the mod needs. These are the methods
`mod-horizon` implements; the trait has more.

| Hook | Signature |
| --- | --- |
| `blocks` | `(&self, context: &RegistrationContext, event: &mut BlocksEvent<'_>)` |
| `items` | `(&self, context: &RegistrationContext, event: &mut ItemsEvent<'_>)` |
| `server_about_to_start` | — |
| `server_starting` | `(&self, host: &mut dyn ServerHost, event: &mut ServerStartingEvent)` |
| `server_started` | `(&self, host: &mut dyn ServerHost, event: &mut ServerStartedEvent)` |
| `server_stopping` | `(&self, host: &mut dyn ServerHost, event: &mut ServerStoppingEvent)` |
| `server_stopped` | `(&self, host: &mut dyn ServerHost, event: &mut ServerStoppedEvent)` |
| `register_commands` | `(&self, host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>)` |
| `run_mod_command` | — |
| `server_tick` | `(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>)` |
| `player_tick_pre` | `(&self, host: HostSide<'_>, event: &mut PlayerTickPreEvent)` |
| `player_tick_post` | `(&self, host: HostSide<'_>, event: &mut PlayerTickPostEvent)` |
| `level_tick_pre` | `(&self, host: HostSide<'_>, event: &mut LevelTickPreEvent)` |
| `level_tick_post` | `(&self, host: HostSide<'_>, event: &mut LevelTickPostEvent)` |
| `level_load` | `(&self, host: &mut dyn ServerHost, event: &mut LevelLoadEvent<'_>)` |
| `level_unload` | `(&self, host: &mut dyn ServerHost, event: &mut LevelUnloadEvent<'_>)` |
| `game_rule_changed` | `(&self, host: &mut dyn ServerHost, event: &mut GameRuleChangedEvent<'_>)` |
| `player_logged_in` | `(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>)` |
| `player_logged_out` | `(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>)` |
| `player_respawned` | `(&self, host: &mut dyn ServerHost, event: &mut PlayerRespawnedEvent<'_>)` |
| `player_clone` | `(&self, host: &mut dyn ServerHost, event: &mut PlayerCloneEvent<'_>)` |
| `player_died` | `(&self, host: &mut dyn ServerHost, event: &mut PlayerDiedEvent<'_>)` |

Events are `&mut`. The source names `Hooks::blocks` and `Hooks::items` as the
counterparts of NeoForge's `RegisterEvent`. A hook can refuse what it cannot carry, and a
cancelling injection is counted rather than guessed.

Types seen in use: `RegistrationContext`, `BlocksEvent`, `ItemsEvent`, `PackageKind`,
`Block`, `BlockShapes`, `BlockStateProperty`, `Item`, `Rarity`, `Tag`, `Nbt`, `Compound`,
`Holder`, `Value`, `Attachments`, `AttachmentHost`, `AttachmentAccess`, `AttachmentError`,
`Lifecycle`, `NativeError`, `NativeJar`, `BackendRef`, `Host`, `HostSide`, `ServerHost`,
`PlayerRef`, `EntityRef`, `Hand`, `ItemStack`, and `brigadier::CommandArgument`.

## The hook catalog (verified)

Read from `crates/horizon-mod-vocab/src/hooks/*.rs` of the mirror at `8c40222`. The
official repository is LGPL-3.0; only the mapping facts were taken: each hook's name,
side, contract, and the Java event or vanilla method it answers for.

| Fact | Value |
| --- | --- |
| Hooks declared | 819 |
| Side | server 479, client 238, both 102 |
| Contract | listen 439, cancel 198, collect 118, replace 64 |
| With a NeoForge counterpart | 802, of which 329 say why there is none |
| With a Fabric counterpart | 4 |
| Naming a vanilla method | 75 |
| Naming something in Java | 549 |

`crates/j2h-core/src/hooks.rs` is generated from this catalog by
`tools/import_horizon_hooks.py`.

| Java | Official hook |
| --- | --- |
| `ServerTickEvent.Pre`, `ServerTickEvent.Post` | `server_tick` |
| `RegisterCommandsEvent` | `register_commands` |
| `ClientTickEvents.END_CLIENT_TICK` (Fabric) | `client_tick_post` |
| `BlockBehaviour.useItemOn` (vanilla) | `use_item_on` |
| `BreakBlockEvent` | `break_block` |

What the catalog does not declare:

- `BlockEvent.BreakEvent` has no hook under that name. The porter's table renames it to
  `BreakBlockEvent`, and j2h follows that table. `RegisterPayloadHandlersEvent` has no
  hook.
- `PlayerInteractEvent` itself has none; its eight inner events do.
- Only four hooks name a Fabric callback. Every other Fabric or Quilt callback is
  mapped by hand in `crates/j2h-core/src/loader_events.rs` (162 entries, checked against
  the Fabric API at `93c2466`), or listed as having no hook in the
  [compatibility matrix](../COMPATIBILITY_MATRIX.md).

## What this changes for j2h

- The 786-hook catalog from Phase 1 described the fork's native-hooks API. The official
  API is `mod_api::Hooks`. The old catalog is obsolete.
- `RequiredCapability::hook_hints` (IR version 2) is a list of hints, each with the hook
  name, where the name came from (`official-catalog` or `hand-written`) and what the
  mapping rests on. Official hints are looked up in `hooks.rs`, hand-written ones in
  `loader_events.rs`. An event neither names gets no hint and the feature says so.
- The porter was built and run on the seven fixtures. What it writes, and the hand-off,
  are in [the porter hand-off note](2026-12-03-porter-handoff.md).
- The manifest shape is known, so packaging can be designed against it.

## Not verified

- The complete manifest field list, and what `cargo horizon-mod hooks` prints.
- The catalog was read from a mirror. It is current as of 2026-11-30 and may have
  moved since.
- The layout of a `.hmod` beyond "a flat zip".
- An SDK. The official repository answers 404 for its releases and the mirror publishes
  none, so nothing has been compiled against a pinned SDK. The route to one is known
  (see the hand-off note); a `HORIZON_SDK_BASE` mirror or access to the releases is
  needed.
