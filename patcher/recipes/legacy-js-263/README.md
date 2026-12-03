# Build the 26.3 legacy JavaScript overlay

Run this from the public source root after Gaius Patcher stages its `toolRoot` from the player's local 26.3 installation. The same command works from a release driver using the absolute path to `build.py`.

```sh
python3 -IB patcher/recipes/legacy-js-263/build.py \
  --tool-root "$toolRoot" --out "$overlay"
```

The public export requires a locally generated frozen manifest. After generating the
ordinary 26.3 PatchKit manifests, run
`python3 -I patcher/tools/local-metadata.py legacy-js --work "$WORK" --out "$GAIUS_LOCAL_METADATA_DIR"`.
The command uses the verified 26.3 client and PatchKit's offline Maven dependencies.
The private checkout continues to use its sealed edit script.

Choose a fresh output directory. Keep the patcher's `PATH` (Node, jq, Bash and JDK tools), `GAIUS_JAVA_HOME`, `GAIUS_MAVEN_REPOSITORY` and `GAIUS_COLLECTIONS_263_CACHE` in the environment. Use absolute paths for the provisioned inputs. `GAIUS_VINEFLOWER_JAR` defaults to the locked JAR in `port/work/tools`. Mount the staged tool root and tool caches read-only when running in a sandbox. Give the output parent and system temporary directory write access. The script prints the output path after the `js` target, member check and frame check succeed. Downstream builds can set `GAIUS_OVERLAY_DIRECTORY` to this path.

## Inputs and provenance

- `manifest.json` and `edits/` encode the historical versions of 33 Gaius paths. The 28 edit scripts in the private checkout cover 24 changes and four additions. Five entries record deletions. These are the project's GPU, render seam, browser adapter and patcher sources and its JS patch manifest. Game class names in patcher code identify patch targets. Each path is checked against its before and after SHA-256, including required absences. A path already at its result is accepted. Unrelated stage files can vary.
- The patcher has already reconstructed four same-package Java sources on the player's machine. Each must match the `result` digest in the corresponding public `patcher/patches/26.3/*.gpatch` before compilation. Use the `toolRoot` containing these files and the prepared `port/work/26.3` and `port/work/tools` inputs.
- `classlib.json` pins the twenty TeaVM sources used by the historical JS compiler input set. Existing matching sources in the staged classlib source directory are reused. The public `apply-teavm-classlib.py` recipe produces missing sources offline from the locked TeaVM and Vineflower JARs with `--file-streams --hash-set --wasmgc-263`. The final option selects the extra source edits. The compiler target remains `js`. The ordinary JS `TInflaterInputStream` has a different, known result hash and is replaced in the temporary copy. Other unexpected staged content fails verification.
- `build.py` copies the overlay source inputs, shares the staged launcher and tool directories for reads, and calls `port/scripts/build-overlays.sh` in the working copy. The public script generates the bridges there from the local client JAR. Only the completed overlay is moved to `--out`. Generated Java, game files and compiled outputs belong in the player's local build area.

For source-only verification against a pristine rel12 public export, the standalone entry point retains its full-tree check. Run `python3 -IB patcher/recipes/legacy-js-263/apply.py --source "$exportRoot" --check`. Add `--out "$newSourceTree"` in place of `--check` to keep the projection. `build.py` uses the path checks on a prepared tool root.
