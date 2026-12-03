# Implementation plan

## Where the project is

| Phase | Goal | Status |
| --- | --- | --- |
| 0 | Research the target and decide what j2h converts for | **open** |
| 1 | Safe intake, loader metadata, bytecode analysis | done |
| 2 | The IR, the JSON report, the command line with resume and cache | done |
| 3 | Content conversion | not started |
| 4 | Behaviour conversion | not started |
| 5 | Differential evidence and packaging | not started |

Phases 1 and 2 are in the repository with 82 tests: 36 unit tests in `j2h-core`, 22
fixture tests over seven real mod jars, 13 hostile-archive tests and 11 pipeline tests.

## Phase 0 — Research and target decision (open)

The target moved while j2h was being built. The findings are in
[the target landscape](research/2026-12-03-target-landscape.md). What is open:

- **Which target.** The official Horizon mod API has merged. A community fork, Sunrise,
  has its own mod API, tool and package format, and Horizon has said it will use
  Sunrise's names where both ship the same capability. j2h's IR is target-neutral; the
  conversion stages are not.
- **An SDK.** The official project had published no SDK nightly since the mod API merged,
  as of the middle of November 2026. Nothing has been built against a real SDK.
- **The hook catalog.** The 786-hook catalog read during Phase 1 came from a fork that
  has since stopped. It has to be re-derived from the SDK of whichever target is chosen.

Done when: the target is named, an SDK is pinned, and the hook names the IR hints at
have been checked against it.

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

## Phase 3 — Content conversion (not started)

Turn `content` features into a package the target accepts.

- Carry assets and data over, with the data upgrades the target expects.
- Write block and item definitions for registered content, with the properties the Java
  constructor set.
- Keep the references between data files intact, so a renamed id is renamed everywhere.

Done when: the content-only fixture converts to a package that passes the target's
`check` and loads with all 29 features present, and no Java is involved.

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

1. Settle Phase 0. Everything after it depends on the answer.
2. Build a corpus of real mods, one per loader and per size class, and measure what the
   analyzer reads and what it misses. The fixtures are small and hand-written.
3. Phase 3, then Phase 4, then Phase 5, each against the corpus.

## Risks

| Risk | What it means | What to do about it |
| --- | --- | --- |
| The target moves | Two mod APIs, with names converging but no aliases | Keep the IR target-neutral; decide before Phase 3. |
| The research fork is dead | The hook catalog from Phase 1 may be wrong | Re-derive it from the SDK. |
| Prior art | The target's porter already carries assets and data over; a separate project interprets Java jars | Do not duplicate the porter. Reuse it, or replace it deliberately. |
| Licences | Sunrise's code is under PolyForm Shield with additional terms; the dead fork is MIT; upstream Horizon is LGPL-3.0 | Copy no code from any of them without review. j2h is MIT OR Apache-2.0. |
| Analysis depth | One method's stack, one step back from a call | Measure on real mods; deepen where the corpus shows misses. |
| Obfuscated mods | Intermediary and SRG names hide what a class is | Document it; consider a remapping step. |
| Scope | "Universal" is a large claim | Report coverage per mod instead of claiming it. |

## Questions for the owner

1. Which target does j2h convert for: official Horizon, Sunrise, or both behind one IR?
2. Is a native mod with no Java the only acceptable output?
3. Should j2h call the target's porter for asset and data carry-over, or do its own?
