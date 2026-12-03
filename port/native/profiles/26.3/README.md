# 26.3 worker kernel source profile

`GAIUS_FEATURES_KERNEL=1` (or `--features-kernel` for a standalone build) selects
the `gaius-worldgen-wasm/features-kernel` Cargo feature. Without opt-in, the build
uses the original workspace. An inherited environment opt-in is ignored for a
different `GAIUS_MINECRAFT_VERSION`. No prebuilt kernel is a build input.

`runtime.patch` is a source delta against existing Gaius Rust crates. Applying it
in a fresh workspace keeps source locations and Cargo metadata stable for the
other releases. It carries the project's worker memory counters, checked mesh
word calculation, and load-features job ID. The profile neither changes the lockfile
nor replaces the shader translator. `prepare.py` uses local files only; Git history
is not needed.

## Generate the FEATURES codec table locally

From the repository root, use Python 3.11+, a JDK 25 `java` on `PATH`, and the
local launcher directory containing the original 26.3 descriptor, client JAR and
libraries. Choose a new file in a private directory outside this checkout.

```sh
python3 port/native/profiles/26.3/generate_schema.py "$MINECRAFT_DIR" "$PRIVATE_DIR/schema_data.rs"
```

The runner pins the official descriptor by SHA-256, checks the client against
`port/versions/26.3.json` and verifies each platform-independent library against
the descriptor before starting Java. The probe loads the JAR's server data and
tags. It encodes every named configured and placed feature with its live codec,
expanding block-state provider holders inline. For every registered type it
collects the map codec's keys. For every accepted typed object it removes one
field at a time and asks the codec to decode the result. Types sharing a name
within a kind use the union of allowed fields and the intersection of required
fields across observed families. A type with no samples has no observed
required fields. The placed root uses its own codec and the ABI's zero count.

The output defines `SCHEMAS` using `super::schema::SchemaRow`. Keep the generated
table with local build artifacts. To exercise the generator and compile its
output, run the following with `rustc` available as well.

```sh
GAIUS_SCHEMA_GAME_DIR="$MINECRAFT_DIR" python3 -B port/native/profiles/26.3/test_generate_schema.py
```

The standalone generator supplies the codec table. Building the three FEATURES
jobs also requires a worldgen program loader, placement and feature execution,
and bit-compatible numerical routines. The opt-in build continues to report the
missing Cargo feature until those implementations are available.
