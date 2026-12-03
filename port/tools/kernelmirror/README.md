# Kernel mirror guard

The mirror manifest names exact vanilla owner/name/JVM-descriptor identities and their
applicable profiles. It deliberately watches complete mirrored classes, including private,
synthetic, constructor and static-initializer methods. This is conservative: an unrelated
method change in a watched class can require review. No class or method wildcard is used
when hashing or deciding whether to run a kernel.

`shaderxlat` is an explicit non-Java mirror: its contract is the shader corpus rather than
a vanilla Java algorithm. It still requires a profile approval and honours the runtime gate.
Noise is a dependency of mesher and worldgen, so a noise refusal disables both dependants.

Kernel declarations may specify an exact `profiles` list. A scoped family is absent from
other profiles' locks and tables; an omitted list preserves the existing all-profile behavior.
The `features` family applies only to 26.3 and depends on `worldgen`. FEATURES still uses
the worldgen module and transport, but both family approvals are required for its jobs.
Its class inventory is extracted from Rust `mirror-of` annotations, checked against the
real named jar, and expanded to every declared method by `ClassHasher --list-methods`.
Regenerate identities before the ordinary lock/review/table flow:

```sh
node port/scripts/features-kernel/mirror-classes.mjs --profile 26.3 --check
node port/scripts/features-kernel/mirror-methods.mjs
node port/scripts/features-kernel/mirror-methods.mjs --check
node --test port/scripts/features-mirror.test.mjs
```

This expansion never changes approvals or writes bytecode hashes into the manifest.
The exact additive approval and unchanged-profile evidence are recorded in
`port/native/reviews/features-lock-entry.json`.

## Offline commands

Use the locally remapped `port/work/<profile>/client-named.jar`, Node and a JDK that can
read that profile's class-file version. The tool invokes Java with `-Xmx3g` by default and needs no
Maven, npm or third-party dependencies. `GAIUS_JAVA_HOME`/`JAVA_HOME`, `GAIUS_WORK`,
`--java-home`, `--work` and `--jar` can select existing local inputs.
`--java-heap 2g` or `GAIUS_KERNELMIRROR_JAVA_HEAP=2g` bounds the hasher on
memory-constrained hosts without changing the hashes or approval contract.

```sh
node port/tools/kernelmirror/kernelmirror.mjs generate --check
node port/tools/kernelmirror/kernelmirror.mjs gate --check
node port/tools/profilegen/profilegen.mjs --check
node port/tools/kernelmirror/kernelmirror.mjs generate --profile "$MC" --out-dir "$REPORT"
node port/tools/kernelmirror/kernelmirror.mjs diff "$PREVIOUS_LOCK" "$REPORT/$MC/kernel-mirror.lock"
node port/tools/kernelmirror/test-kernelmirror.mjs
node port/scripts/kernel-mirror-smoke.mjs
```

`generate` writes method locks; it never updates approvals. `gate` writes the per-profile
`kernel-semantics.json`. `table --profile <id>` emits the freshly evaluated gate on stdout.
`--check` writes nothing and fails on stale outputs; `--warn` reports differences or missing
inputs without failing CI. `diff` accepts two exact lock paths or profile IDs and emits
every method's `UNCHANGED`, `BODY`, `SIGNATURE` or `GONE` status and each kernel's decision.
Added methods and alternate descriptors are `SIGNATURE`; a missing method without an
alternate is `GONE`. Declaration, semantics and dependency changes also disable kernels.

## Hash and approval contract

`targetHash` is SHA-256 of normalized class-file bytecode, not of `javap` text. Constants
are resolved to symbolic values, owners, names and descriptors, including bootstrap method
handles/arguments. Branch, switch and exception-table targets use instruction ordinals;
`ldc_w`, wide branch encodings and wide local encodings lose index/offset noise. Access
flags, opcodes, operands, numeric bit patterns and exception handlers remain significant.
Debug tables, stack maps, class-file version and compiler resource bounds are ignored.
The normalization version is part of the lock and the hash input.

`port/versions/*.json` holds the separately reviewed `kernelMirror.lockSha256` and default
`enabled` booleans. The digest binds the exact UTF-8/LF lock bytes to that profile. A new
profile, stale approval, missing jar, missing method, changed body/signature, expanded mirror
set or malformed lock fails closed. Regenerating a changed lock cannot approve it by itself.
Profilegen derives checked-in tables without requiring jars; build staging additionally
re-inspects the selected jar and embeds the fresh decision in `kernels/kernel-mirror.js`
next to `kernels/kernel-semantics.json`. Portable HTML and hashed Pages assets preserve it.
Server Workers receive that same table and validate their profile identity.

Java hosts and JS runtimes/facades check the gate before submission. A disabled family
returns `needs-vanilla` / `NEEDS_VANILLA`, false availability, or the existing transient
callback, without creating workers or dispatching jobs. Query switches cannot override it.

## Bringing up a profile after a diff

1. Keep the family disabled. Save a candidate lock outside the reviewed profile directory,
   then compare it to the prior lock. Never copy the old approval into a new profile.
2. Inspect actual named jars with `javap -J-Xmx3g -p -s -classpath <jar> <owner>`.
   Update explicit owner/name/descriptor/profile entries for moved or changed methods and
   include their mirrored helpers, static tables and synthetic bodies. Do not infer a
   descriptor from a source comment or a simple method name.
3. Review the Rust port and profile `kernelSemantics` against the changed vanilla methods.
   Re-run the existing JVM golden harness and native parity fixtures using local caches,
   `cargo --offline --locked -j 4` and Java `-Xmx3g`. Any unsupported semantics must continue
   to decline. A matching method hash is not evidence of kernel/vanilla numeric parity.
4. Only after review, install the candidate lock and explicitly update that profile's
   `kernelMirror.lockSha256` and approved defaults. Preserve intentional off defaults.
   Run profilegen `--write`, then all three `--check` commands and the two smoke tests.
5. Stage the selected profile through the normal build scripts, inspect the embedded table
   and verify fallback. Commit the manifest, lock, approval, table and parity evidence
   coherently. Warn-mode CI is diagnostic; the staging/runtime guard is the fail-closed gate.

The guard is limited to the explicit watched method set, not a transitive proof of all
external classes, hierarchy metadata, data packs, registries, resources or JVM libraries.
Extend the manifest when porting new vanilla helpers. Complete-class coverage reduces
omissions but can yield false positives; it does not replace human review and golden parity.

The schema-only `meshVertexStride` review is recorded in
`port/native/reviews/mesh-vertex-stride.json`. It binds the prior approved and new lock
digests, unchanged method counts, named jar hashes, live JVM vertex-format evidence and
preserved defaults. It does not approve any later method or semantics change.

The additive ordinary-ore family (`ore`, a dependant of `worldgen`) is recorded in
`port/native/reviews/ore-lock-entries.json`. It binds each profile's previous and new lock
digests, shows that every pre-existing method hash is unchanged and only ore methods were added,
pins the ore method set, the named jar hashes and the independent ASM oracle fixtures, and
documents that `ore` stays disabled by default (`PROFILE_DEFAULT_OFF`) in every profile. It does
not approve enabling the family.

## Public export

Run `python3 -I patcher/tools/local-metadata.py kernel --work "$WORK" --out "$METADATA"`
from the public source root. `$WORK` is the external directory of verified official clients.
It contains all three profiles for the merged TOML, including the locally remapped
`1.21.11/client-named.jar` and its official mappings. An optional `--profile` limits the
locks written. Set `GAIUS_LOCAL_METADATA_DIR` to `$METADATA` for downstream commands.
The private checkout continues to consume its reviewed files.

`watch-selection.json` stores the project's class selections as zero-based positions in
lexicographically sorted `.class` ZIP entry names. Each named class catalog is pinned by
SHA-256 over the LF-terminated list. Every selected class contributes all declared methods,
including private, abstract, synthetic, constructors and static initializers. The generator
merges identical signatures across profiles and preserves historical TOML ordering, including
the earlier ore group. When reviewing selections for a different catalog, recompute positions
against that catalog and review the resulting manifest and lock changes independently.
