#!/usr/bin/env bash
# Rebuilds the test fixtures: compile-only API stubs, the fixture mods, and
# the jars the Rust tests read. Needs a JDK (javac) and zip; the jars are
# committed so `cargo test` works without either.
set -euo pipefail
cd "$(dirname "$0")"
OUT=build
FIX=../crates/java2horizon/tests/fixtures
rm -rf "$OUT/stubs" "$OUT"/mods
mkdir -p "$OUT/stubs" "$FIX"
javac -nowarn -d "$OUT/stubs" $(find stubs -name '*.java')
# The stubs double as a dependency jar: tests resolve Fabric/Quilt Event<T>
# generics from it, as they would from a real Fabric API or QSL jar.
(cd "$OUT/stubs" && zip -q -r -X "$OLDPWD/$FIX/stub-api.jar" .)
for mod in mods/*/; do
  name=$(basename "$mod")
  classes="$OUT/mods/$name/classes"
  mkdir -p "$classes"
  if [ -d "$mod/src" ]; then
    javac -nowarn -cp "$OUT/stubs" -d "$classes" $(find "$mod/src" -name '*.java')
  fi
  cp -r "$mod/resources/." "$classes/"
  (cd "$classes" && zip -q -r -X "$OLDPWD/$FIX/$name.jar" .)
  echo "built $name.jar ($(find "$classes" -type f | wc -l) files)"
done
