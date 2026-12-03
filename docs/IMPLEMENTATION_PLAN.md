# Implementation plan

## Where the project is

| Phase | Goal | Status |
| --- | --- | --- |
| 0 | Research the target and decide what j2h converts for | target decided, catalog mapped; SDK open |
| 1 | Safe intake, loader metadata, bytecode analysis | done |
| 2 | The IR, the JSON report, the command line with resume and cache | done |
| 3 | Content: hand off to the porter and check the result | not started |
| 4 | Behaviour conversion | not started |
| 5 | Differential evidence and packaging | not started |

Phases 1 and 2 are in the repository with 89 tests: 42 unit tests in `j2h-core`, 23
fixture tests over seven real mod jars, 13 hostile-archive tests and 11 pipeline tests.

## Phase 0 — Research and target decision

**Decided on 2026-12-03:**

- **Target**: the official Horizon mod API. See
  [the official mod API note](research/2026-12-03-official-mod-api.md) for what is known
  about it.
- **Assets and data**: the target's own porter carries them over. j2h does not copy
  assets or upgrade data files.

- **The hook catalog.** The official catalog was read from a public mirror of the
  repository (commit `8c40222`, 2026-11-30): 819 hooks, 549 of which name something in
  Java. `crates/j2h-core/src/hooks.rs` is generated from it, and the IR's hook hints are
  looked up there. The catalog from Phase 1 is obsolete.

**Still open:**

- **An SDK.** A post-merge SDK exists (the Nightly of 2026-11-20 is pinned by a public
  mod), but nothing has been built against one.
- **Fabric and Quilt events.** The catalog declares a Fabric counterpart for four hooks
  only. Every other Fabric or Quilt event needs a mapping written by hand.
- **The porter's interface.** What j2h hands the porter, and what it gets back, is not
  yet defined.

Done when: an SDK is pinned, and every Java event and game method j2h recognizes is
mapped to an official hook or listed as having none.

## Phase 1 — Intake and analysis (done)

- Archive reading under limits, with unsafe paths refused.
- Loader metadata for Fabric, Quilt, NeoForge and Forge.
- A class file parser and an abstract interpreter over each method's operand stack.
- Rules for registrations, events, mixins, overrides, API use, the call graph, and
  uncertainties for what cannot be read.

## Phase 2 — IR, report, command line (done)

- `JavaHorizonIR` version 1: features with sources, dependencies, inputs, outputs, state
  changes, side effects, a proposed route, required capabilities, evidence and
  confidence.
- `java2horizon inspect` for a readable summary, `java2horizon analyze` for
  `report.json`, `ir.json`, `analysis.json` and `run.json`.
- Resume per stage and a cache by input fingerprint, with every document checked against
  its recorded hash before it is reused.

## Phase 3 — Content: hand off to the porter (not started)

The porter carries assets and data over and upgrades them. j2h's part is to say what
should be there and to check that it is:

- Give the porter the list of content features, with their ids and namespaces.
- Check the result against the IR: every content feature is present, every id kept, every
  reference between data files intact.
- For content that only exists in code (a block registered with properties but no
  blockstate file), record what the porter cannot produce.

Done when: the content-only fixture goes through the porter and all 29 features are
found in the result, with the differences reported per feature.

## Phase 4 — Behaviour conversion (not started)

Turn `hooks` features into code.

- Match each feature's required capabilities against the pinned SDK's hook catalog.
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

1. Get an SDK and pin it.
2. Write the Fabric and Quilt event mappings the catalog does not declare.
3. Define the hand-off to the porter.
4. Build a corpus of real mods, one per loader and per size class, and measure what the
   analyzer reads and what it misses. The fixtures are small and hand-written.
5. Phase 3, then Phase 4, then Phase 5, each against the corpus.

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
