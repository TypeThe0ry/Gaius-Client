package dev.gaius.gpu.webgpu;

import org.teavm.jso.JSBody;

/**
 * Opt-in (GAIUS_SHADER2=1 builds only): the page publishes per-pipeline WGSL for shader packs through
 * globalThis.GaiusShaderOverride. Not part of the default tree, so default classes are unchanged.
 */
final class ShaderOverrideGlue {
    private ShaderOverrideGlue() {
    }

    @JSBody(script = "var o = globalThis.GaiusShaderOverride; return !!(o && typeof o.program === 'function' && (typeof o.active !== 'function' || o.active()));")
    static native boolean active();

    @JSBody(params = "name", script = "var r = globalThis.GaiusShaderOverride.program(name); return r ? [r.vertexCode, r.vertexEntry, r.fragmentCode, r.fragmentEntry].join('\\u0000') : null;")
    private static native String programJs(String name);

    static String[] program(String pipelineName) {
        String joined = programJs(pipelineName);
        return joined == null ? null : joined.split("\u0000", -1);
    }
}
