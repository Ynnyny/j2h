# Implementation plan

## Where the project is

| Phase | Goal | Status |
| --- | --- | --- |
| 0 | Research the target and decide what j2h converts for | done, except that no SDK could be fetched |
| 1 | Safe intake, loader metadata, bytecode analysis | done |
| 2 | The IR, the JSON report, the command line with resume and cache | done |
| 3 | Content: hand off to the porter and check the result | done |
| 4 | Behaviour conversion | not started |
| 5 | Differential evidence and packaging | not started |

Phases 1 to 3 are in the repository with 132 tests: 76 unit tests in `j2h-core`, 24
fixture tests over seven real mod jars, 13 hostile-archive tests, 11 pipeline tests and
8 tests of the porter check.

## Phase 0 — Research and target decision

**Decided on 2026-12-03:**

- **Target**: the official Horizon mod API. See
  [the official mod API note](research/2026-12-03-official-mod-api.md) for what is known
  about it.
- **Assets and data**: the target's own porter carries them over. j2h does not copy
  assets or upgrade data files.

- **The hook catalog.** The official catalog was read from a public mirror of the
  repository (commit `8c40222`, 2026-11-30): 819 hooks, 549 of which name something in
  Java. `crates/j2h-core/src/hooks.rs` is generated from it, and the IR's official hook
  hints are looked up there. The catalog from Phase 1 is obsolete.
- **Fabric, Quilt and renamed NeoForge events.** The catalog declares a Fabric
  counterpart for four hooks only. `crates/j2h-core/src/loader_events.rs` holds the
  hand-written mappings for the other 162 Fabric callbacks, checked against the Fabric
  API at `93c2466`, and the porter's 18 renames of NeoForge events changed after 1.21.1.
  The IR marks each hint as `official-catalog` or `hand-written`.
- **The porter.** `horizon-port-pack` and `horizon-mod-api` were built from the mirror,
  and the porter was run on the seven fixtures. What j2h hands it and checks is in
  [the porter hand-off note](research/2026-12-03-porter-handoff.md).

**Still open:**

- **An SDK.** A post-merge SDK exists (the Nightly of 2026-11-20 is pinned by a public
  mod), but it is published on a repository that answers 404 here, and the mirror has
  none. The route is known: the tool `cargo-horizon-mod` is installed from
  `horizon-rust/horizon`, and `cargo horizon-mod new` or `check` fetches the pinned
  build's SDK into `.horizon/sdk/`. What is needed is a `HORIZON_SDK_BASE` (a mirror URL
  or a folder) or access to the official releases. Nothing has been built against one.
  See [the porter hand-off note](research/2026-12-03-porter-handoff.md).

Done when: an SDK is pinned, and every Java event and game method j2h recognizes is
mapped to an official hook or listed as having none. The mapping is done; the SDK is
not.

## Phase 1 — Intake and analysis (done)

- Archive reading under limits, with unsafe paths refused.
- Loader metadata for Fabric, Quilt, NeoForge and Forge.
- A class file parser and an abstract interpreter over each method's operand stack.
- Rules for registrations, events, mixins, overrides, API use, the call graph, and
  uncertainties for what cannot be read.

## Phase 2 — IR, report, command line (done)

- `JavaHorizonIR` version 2: features with sources, dependencies, inputs, outputs, state
  changes, side effects, a proposed route, required capabilities, evidence and
  confidence.
- `java2horizon inspect` for a readable summary, `java2horizon analyze` for
  `report.json`, `ir.json`, `analysis.json` and `run.json`.
- Resume per stage and a cache by input fingerprint, with every document checked against
  its recorded hash before it is reused.

## Phase 3 — Content: hand off to the porter (done)

The porter carries assets and data over and upgrades them. j2h's part is to say what
should be there and to check that it is. `java2horizon check-carry <ir.json> <porter
output dir>` does the check. It does not run the porter.

- It reads the porter's `carry/` tree and `carry-report.json` for ids. `check.json` is
  read for the porter's verdict and summary only: its `skipped` lines are counts and
  reasons, not ids.
- Every content feature of the IR gets a status: `carried` (its files are in `carry/`),
  `declared` (the porter wrote a Horizon declaration for it), `implied` (an item whose
  block was declared), `kept` (carried as it was: the porter has no Horizon form for
  it), `left_out` (the porter names it and says why), `code_only` (it exists only in
  the mod's code, so there is no file to carry), `missing` (not there, and nothing said
  about it) or `refused` (the porter declined the mod).
- Declarations in `carry/` that no feature explains are listed.
- With `--events <file>`, the table `horizon-port-pack events` prints is compared with
  the IR's hook hints for NeoForge events and capabilities: `agree`, `differ`,
  `porter_only` or `not_scanned`.
- The exit code is 1 when a feature is missing or an answer differs.

Done when: the content-only fixture goes through the porter and all 29 features are
found in the result, with the differences reported per feature. `check-carry` reports 15
carried, 11 declared, 1 implied, 1 kept (`ruby_custom`) and 1 left out (`ruby_crate`),
and none missing. The other six fixtures are checked the same way in
`crates/java2horizon/tests/carry.rs`, against the porter's real output.

## Phase 4 — Behaviour conversion (not started)

Turn `hooks` features into code.

- Match each feature's required capabilities against the pinned SDK's hook catalog.
- Map the overridden game methods the catalog names only through an event (`Item.use` is
  `use_item` by way of `PlayerInteractEvent.RightClickItem`) in the hand-written table.
- Generate the mod crate: one `impl Hooks`, the handlers, the state they keep.
- For every handler with no matching hook, record a gap with what it needed. Never
  silently drop behaviour.

Done when: the fabric-basic and neoforge-basic fixtures produce a crate that compiles
against the pinned SDK, and every event handler and overridden method is either
implemented or listed as a gap.

## Phase 5 — Evidence and packaging (not started)

- Tests that compare what the Java mod does with what the converted mod does, per
  feature, recorded in the feature's `tests` status.
- Packaging into the target's format and validation with its tool.

Done when: a converted mod carries, for every feature, either a passing test or a
written reason why it could not be tested.

## Next steps, in order

1. Build a corpus of real mods, one per loader and per size class, and measure what the
   analyzer reads and what it misses. The fixtures are small and hand-written. Run
   `check-carry` on each against the porter's result.
2. Read official mods from the public mirror of the mod registry, for real `impl Hooks`
   code to generate against.
3. Get an SDK and pin it. It needs the owner: a `HORIZON_SDK_BASE` mirror or folder, or
   access to the `horizon-rust/horizon` releases. Phase 4 is done when a generated crate
   compiles against it.
4. Phase 4, then Phase 5, each against the corpus.

## Risks

| Risk | What it means | What to do about it |
| --- | --- | --- |
| The target moves | Sunrise is a fork with its own API; Horizon adopts Sunrise's names where both ship a capability | The target is decided: official Horizon. Keep the IR target-neutral so a second target stays possible. |
| The research fork is dead | The hook catalog from Phase 1 may be wrong | Re-derive it from the SDK. |
| Prior art | The target's porter already carries assets and data over; a separate project interprets Java jars | The porter is used by decision. Do not duplicate it. |
| Licences | Sunrise's code is under PolyForm Shield with additional terms; the dead fork is MIT; upstream Horizon is LGPL-3.0 | Copy no code from any of them without review. j2h is MIT OR Apache-2.0. |
| Analysis depth | One method's stack, one step back from a call | Measure on real mods; deepen where the corpus shows misses. |
| Obfuscated mods | Intermediary and SRG names hide what a class is | Document it; consider a remapping step. |
| Scope | "Universal" is a large claim | Report coverage per mod instead of claiming it. |

## Questions for the owner — answered 2026-12-03

1. **Which target?** The official Horizon mod API.
2. **Who carries assets and data?** The target's porter.
3. **How is the code pushed?** With a token the owner provides in the environment.
