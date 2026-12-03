# The porter's own output on the fixture mods

Each directory is what `horizon-port-pack check <fixture>.jar <out>` wrote on
2026-12-03, and each `.events.txt` is what `horizon-port-pack events
<fixture>.jar` printed. The porter is Horizon's own tool, built from the public
mirror `rdbtCVS/horizon` at `8c40222`; these are its output files, kept so the
tests in `tests/carry.rs` can check j2h against them without the porter.

The input is the fixture jars in the parent directory, which `fixtures/build.sh`
builds from the mod sources under `fixtures/mods`.
