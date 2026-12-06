# Shader Packs preview for 26.3 WebGPU

Build the usual 26.3 site, then stage a separate opt-in site:

```sh
python3 port/tools/shader-preview/stage.py path/to/site-26.3 path/to/site-26.3-preview
```

Serve the preview directory with the normal Gaius site headers. In a world, open **Options → Video Settings → Shader Packs...**, choose a local ZIP, and select **Preview**. **Apply** keeps the current preview for this page session. **Cancel preview** restores the last applied pack. **OFF** clears it. The world and HUD continue to render when ZIP parsing or shader compilation fails. The regular release site and portable HTML use their existing build path.

The preview supports GLSL 450 `composite` and `final` vertex/fragment pairs under `shaders/` or `shaders/world0/`. Each runs as a full-screen triangle and writes color attachment 0. A fragment shader can read `layout(set=0,binding=0) uniform sampler2D colortex0`. A second pass reads the previous pass's output. The renderer uses separate input and output attachments when sampling, records the preview after built-in world post-processing and before the HUD, and uses the existing shaderc, SPIR-V and `gaius-shaderxlat` pipeline. The preview does not apply Iris property files, geometry programs, custom uniform inputs or additional render targets. Packs are imported locally and stay in browser memory for the page session.

Create the original fixture ZIPs and run the parser smoke test:

```sh
python3 port/tools/shader-preview/fixtures.py /tmp/shader-preview-fixtures
node port/tools/shader-preview/zip-smoke.mjs /tmp/shader-preview-fixtures
```

`settings-audit.mjs` runs the headed UI and rendering checks when passed as `TEXTURE_AUDIT_SCRIPT` to `port/scripts/minecraft-263-singleplayer-cdp.mjs`. Set `SHADER_FIXTURES` to the generated fixture directory. When comparing the OFF paths, set `SHADER_BASE_RUNTIME` to the original quality-runtime asset path from the default site's `gaius-site.json` and add `shaderPreviewAudit=1` to `QUERY`.
