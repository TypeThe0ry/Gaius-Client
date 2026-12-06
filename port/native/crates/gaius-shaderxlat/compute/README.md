# Opt-in compute translator

Build it separately from the stock raster translator:

```sh
cargo build --offline --locked --manifest-path port/native/Cargo.toml \
  --target wasm32-unknown-unknown --profile release-size -p gaius-shaderxlat-compute-wasm
```

Set `CARGO_TARGET_DIR` to a private build directory. The output is
`wasm32-unknown-unknown/release-size/gaius_shaderxlat_compute_wasm.wasm`
under that directory. Do not replace the stock raster translator.
`GAIUS_SHADER2=1 GAIUS_SHADER2_COMPUTE_WASM=/path/to/module.wasm` adds a
content-addressed copy when the shader-pack runtime is staged. A pack still
needs `compute: true` in its `GaiusShader2Pack.load` options; `computeDefines`
can override validated object macros. The WebGL2 backend does not run compute.

```sh
node port/tools/shader2/pack/compute-test.mjs STAGED_SITE COMPUTE_WASM
```

The prototype binds `image.*` resources on WebGPU. An image sampled and
written by the same dispatch is sampled from a snapshot. Raster voxel
producers, storage buffers, indirect dispatch, access to the framebuffer as a
storage texture, and a subpass at the opaque/translucent boundary are not
implemented. Prepare runs at the current pre-world hook; shadow compute runs at
the end of the existing shadow replay, which currently follows world drawing.
