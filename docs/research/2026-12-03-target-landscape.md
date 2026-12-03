# The target landscape, 2026-12-03

What the projects j2h targets look like, what was read from where, and what could not be
checked. Read this before planning conversion work: the ground moved while Phase 1 was
being built.

## Summary

- The **official Horizon mod API has merged** into `horizon-rust/horizon`. The pull
  request the fork tracked, #16941, is described by other projects as merged.
- The **fork this project researched in Phase 1 has stopped.** Its author wrote on
  2026-11-15 that development on it "has stopped". The 786-hook catalog read from it
  (`de8b4e25`) is a historical artifact, not a current API.
- **Sunrise** is a community fork of Horizon with its own mod API, tool, package format
  and porter. It is public and was pushed to on the day this note was written.
- **Decaf** is a separate project that runs Java mod jars inside Sunrise without a JVM, by
  interpreting bytecode. It is an alternative approach to the same problem.

**Decision, 2026-12-03: j2h targets the official Horizon mod API.** What is known about
that API is in [the official mod API note](2026-12-03-official-mod-api.md).

## Official Horizon

| Finding | Source |
| --- | --- |
| "The mod API merge (#16941, fork commit f6f6d20) retired that format [.hnmod]"; the native folder now lists `.hmod` only. | [horizon-rust/horizon#17992](https://github.com/horizon-rust/horizon/pull/17992) |
| "The mod API was merged into this repository (#17145), and the fork is not part of Horizon any more." | [horizon-rust/horizon#17663](https://github.com/horizon-rust/horizon/issues/17663) |
| "development on arismoko/horizon has stopped, so neither fix will be finished there", 2026-11-15. | [horizon-rust/horizon#17369](https://github.com/horizon-rust/horizon/pull/17369) |
| No official Nightly with an `sdk-<sha>` had been published since #16941 merged; the newest official nightly was from 2026-11-13 (as of 2026-11-17). | [Solenopsisbot/decaf#377](https://github.com/Solenopsisbot/decaf/pull/377) |
| Official mods are published as flat `.hmod` packages with `horizon-mod.toml` (`api = "0.2"`, `[native]` pinned to the SDK) and a `mods/<id>.toml` registry entry. | [horizon-rust/horizon-mods#1139](https://github.com/horizon-rust/horizon-mods/pull/1139) |

**Not checked.** `horizon-rust/horizon` could not be reached from the build sandbox: the
GitHub API answers "Not Found" and page fetches fail, although web search returns its
pages. So the merge state, the hook catalog and the SDK were read from other projects'
pages, not from the repository. Whether an SDK can be fetched from the sandbox is unknown.

The Horizon facts in the [compatibility matrix](../COMPATIBILITY_MATRIX.md) come from
`playhorizon.dev/docs`, read on 2026-12-02, and were written for the API as it was before
the merge.

## Sunrise

`sunrise-org/sunrise`: public, 135 stars, pushed 2026-12-03. Its description: "Minecraft:
Java Edition rewritten in Rust, checked against vanilla with differential harnesses.
Sunrise: Forge and Fabric mods, older versions, and the launcher for them."

| Finding | Source |
| --- | --- |
| "Sunrise is a community fork of Horizon"; the site runs at `playsunrise.net`. | [sunrise-org/sunrise-site](https://github.com/sunrise-org/sunrise-site) |
| "Java mods (Fabric, NeoForge, Forge) don't run: Sunrise has no Java. The launcher carries over the data and assets inside their jars, and imports modpacks the same way." | Sunrise `README.md` |
| A mod is one `.smod`: a `sunrise-mod.toml` manifest, `assets/`, `data/`, and for a code mod a Rust crate using `sunrise-mod-api` (library name `mod_api`). One `impl Hooks` marked `#[mod_api::sunrise_mod]`; `ServerHost` and `ClientHost`. | `docs/modding/src/for-agents.md` |
| The tool is `cargo sunrise-mod`: `new`, `check`, `build`, `run`, `pin`, `hooks <words>`, `use-jar <path>`. Ids are `[a-z0-9_]`, at most 64 characters. | the same |
| "Hook names follow NeoForge 26.3. An event is `&mut`." | the same |
| `use-jar` adds "an exact, original Java jar as a passive asset/data source", from a local file or from Modrinth. | `crates/cargo-sunrise-mod/src/jar.rs` |
| A clean-break rule rules out compatibility aliases. Horizon said it will use Sunrise's names where Sunrise already ships the same capability. | [sunrise-org/sunrise#2762](https://github.com/sunrise-org/sunrise/issues/2762) |
| Sunrise's code is under PolyForm Shield with additional terms; code from Horizon is also available under MIT. | Sunrise `README.md` |

Crates in the tree on 2026-12-03 that matter here: `sunrise-mod-api`,
`sunrise-mod-api-gen`, `sunrise-mod-api-macros`, `sunrise-mod-vocab`,
`sunrise-mod-host`, `sunrise-mod-package`, `sunrise-mod-pipeline`,
`sunrise-mod-runtime`, `sunrise-mod-source`, `sunrise-native-build`,
`cargo-sunrise-mod`, `sunrise-port-pack`, `sunrise-jar-fetch`.

`sunrise-port-pack` has the shape the Horizon fork's porter had: jar intake, loader
classification, carry-over, data upgrades, event mapping, an oracle, a report, and
fetching from Modrinth. Its documentation also lists "FML loader APIs and their Sunrise
routes" and "Porting a 1.7.10 mod to Sunrise".

**Not checked.** Sunrise's hook catalog was not read. Its porter was not read beyond its
file list.

## Decaf

`Solenopsisbot/decaf`: public, MIT, 2 stars, pushed 2026-12-03. "A bounded, JVM-free
runtime that runs Fabric/NeoForge/Forge mod jars in Sunrise." It is a Rust class file
interpreter, a loader metadata reader, and a Mixin planner and weaver. Its rule: "every
answer a mod gets is exactly what Java 25, the real game or the real library gives, or
the call is counted as unknown."

Its README's progress table, measured 2026-11-21, shows a large share of mods running to
completion on a dedicated server, and a smaller share on a client.

Source: [Solenopsisbot/decaf](https://github.com/Solenopsisbot/decaf), `README.md`.

## What this means for j2h

- The IR stays target-neutral. `Route` and `RequiredCapability` are where a target is
  named, and they are not yet.
- The hook catalog from Phase 1 must be re-derived from a real SDK before any behaviour
  conversion.
- Asset and data carry-over is solved twice already, by the Horizon porter and by
  Sunrise's. j2h should not write a third.
- Two approaches to Java code exist in the wild: interpret it (Decaf) or rewrite it
  (j2h). They can coexist: an interpreter can serve as an oracle for what a mod does, for
  the differential tests of Phase 5.
