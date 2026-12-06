package dev.gaius.browser;

import java.util.HashMap;
import net.minecraft.client.renderer.block.BlockAndTintGetter;
import net.minecraft.client.renderer.block.FluidRenderer;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.material.FluidState;
import org.teavm.jso.JSBody;

/**
 * Opt-in (GAIUS_SHADER2=1 builds only). While a chunk section compiles and a shader pack is active, the
 * unused high bits of each terrain vertex's packed light carry the face normal and a block-id table index:
 * <pre>
 *   packed bits 8..10   face + 1 (1 down, 2 up, 3 north, 4 south, 5 west, 6 east, 0 unknown)
 *   packed bits 11..15  table index, low 5 bits
 *   packed bits 24..31  table index, high 8 bits (index 0 = no id)
 * </pre>
 * Vanilla only uses 0..240 per light component, so vertex programs recover the light with a mask.
 * The page publishes the table through globalThis.GaiusShaderOverride.blockTable() ("name=index;...").
 * Original Gaius code (MIT); the packing idea is the same as chiikabu/webcraft's, written independently.
 */
public final class Shader2Bits {
    private static boolean tagging;
    private static int current;
    private static int revision = -1;
    private static final HashMap<String, Integer> byName = new HashMap<>();

    private Shader2Bits() {
    }

    @JSBody(script = "var o = globalThis.GaiusShaderOverride; return o && typeof o.tagRevision === 'function' ? o.tagRevision() : -1;")
    private static native int jsRevision();

    @JSBody(script = "return String(globalThis.GaiusShaderOverride.blockTable());")
    private static native String jsTable();

    /** Called once when SectionCompiler.compile starts. */
    public static void begin() {
        Shader2Pack.poll();
        int rev = jsRevision();
        if (rev != revision) {
            revision = rev;
            byName.clear();
            if (rev >= 0) {
                for (String entry : jsTable().split(";")) {
                    int eq = entry.lastIndexOf('=');
                    if (eq > 0) {
                        try {
                            byName.put(entry.substring(0, eq), Integer.parseInt(entry.substring(eq + 1)));
                        } catch (NumberFormatException ignored) {
                        }
                    }
                }
            }
        }
        tagging = rev >= 0;
        current = 0;
    }

    /** Called when SectionCompiler.compile returns. */
    public static void end() {
        tagging = false;
        current = 0;
    }

    /**
     * Opt-in mesh-kernel model table extension: appends one u16 block-id table index per state (the TAGS section,
     * header word @60 = 1) when a shader pack is active; otherwise returns the table untouched.
     */
    public static byte[] augmentTable(byte[] table) {
        begin();
        boolean on = tagging;
        end();
        if (!on || table.length < 64) {
            return table;
        }
        int stateCount = readInt(table, 12);
        byte[] out = java.util.Arrays.copyOf(table, table.length + ((stateCount * 2 + 7) & ~7));
        for (int i = 0; i < stateCount; i++) {
            int blockId = (table[64 + i * 56 + 4] & 255) | (table[64 + i * 56 + 5] & 255) << 8;
            net.minecraft.world.level.block.Block block = BuiltInRegistries.BLOCK.byId(blockId);
            Integer index = block == null ? null : byName.get(BuiltInRegistries.BLOCK.getKey(block).toString());
            int tag = index == null ? 0 : index;
            out[table.length + i * 2] = (byte) tag;
            out[table.length + i * 2 + 1] = (byte) (tag >> 8);
        }
        out[60] = 1;
        return out;
    }

    private static int readInt(byte[] b, int at) {
        return (b[at] & 255) | (b[at + 1] & 255) << 8 | (b[at + 2] & 255) << 16 | (b[at + 3] & 255) << 24;
    }

    private static int bitsFor(BlockState state) {
        Integer index = byName.get(BuiltInRegistries.BLOCK.getKey(state.getBlock()).toString());
        int idx = index == null ? 0 : index;
        return (idx & 31) << 11 | (idx >> 5 & 255) << 24;
    }

    /** Called with each block state before it is tesselated. */
    public static void block(BlockState state) {
        if (tagging) {
            current = bitsFor(state);
        }
    }

    /** Replaces FluidRenderer.tesselate: fluid quads carry the fluid's legacy block id. */
    public static void tesselate(FluidRenderer renderer, BlockAndTintGetter level, BlockPos pos,
            FluidRenderer.Output output, BlockState state, FluidState fluid) {
        int saved = current;
        if (tagging) {
            current = bitsFor(fluid.createLegacyBlock());
        }
        renderer.tesselate(level, pos, output, state, fluid);
        current = saved;
    }

    /** Called for each terrain vertex with its packed light and normal. */
    public static int tag(int light, float nx, float ny, float nz) {
        if (!tagging) {
            return light;
        }
        float ax = Math.abs(nx), ay = Math.abs(ny), az = Math.abs(nz);
        int face;
        if (ax < 1.0E-4F && ay < 1.0E-4F && az < 1.0E-4F) {
            face = -1;
        } else if (ay >= ax && ay >= az) {
            face = ny < 0.0F ? 0 : 1;
        } else if (az >= ax) {
            face = nz < 0.0F ? 2 : 3;
        } else {
            face = nx < 0.0F ? 4 : 5;
        }
        return light | current | (face + 1) << 8;
    }
}
