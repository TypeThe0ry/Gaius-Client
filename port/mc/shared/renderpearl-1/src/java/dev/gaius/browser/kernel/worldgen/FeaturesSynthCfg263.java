package dev.gaius.browser.kernel.worldgen;

import com.mojang.serialization.DynamicOps;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.block.MultifaceSpreader;
import net.minecraft.world.level.block.SculkVeinBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.Property;
import net.minecraft.world.level.levelgen.WorldgenRandom;
import net.minecraft.world.level.levelgen.XoroshiroRandomSource;
import net.minecraft.world.level.levelgen.feature.Feature;

/**
 * Generic synthetic feature cases of the WP6 write stage (JVM diagnostics only, {@code FEATURES_MODE=synth} with
 * {@code -Dgaius.features.synth.cfg=<cases>}): the REAL vanilla {@code Feature.place} of any configured feature that is
 * given as a typed {@code GVAL} value (the wire format of the GFIR value trees), on the scratch region of a saved snapshot
 * frame. The Rust side (port/native/crates/gaius-worldgen/examples/wp6_synth_gen.rs) produces randomised variants of the
 * real configurations; vanilla's codec is the judge of validity.
 *
 * <p>Case file, one case per line, tab separated: {@code frame, rng seed, x, y, z, GVAL (hex), type}, optionally followed
 * by an overlay column of semicolon-separated {@code x,y,z,block[,property=value...]} entries. Overlays use default states
 * with the supplied properties and flags 2,
 * before the feature runs, and are included in the canonical diff. Output
 * ({@code -Dgaius.features.synth.out}), one line per case: {@code index, status, result, draws, sha256}, with status
 * {@code OK} (the feature ran: result true/false, number of {@code next(bits)} draws, SHA-256 of the canonical diff text),
 * {@code REJECT} (vanilla's codec refuses the configuration) or {@code THROW} (place threw: the class name replaces the
 * result). Properties: {@code gaius.features.synth.frames} (frame directory).
 */
final class FeaturesSynthCfg263 {
    private FeaturesSynthCfg263() {
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    private static BlockState overlayState(String[] fields) {
        BlockState state = BuiltInRegistries.BLOCK.get(Identifier.parse(fields[3])).orElseThrow().value().defaultBlockState();
        for (int i = 4; i < fields.length; i++) {
            String[] assignment = fields[i].split("=", 2);
            if (assignment.length != 2) {
                throw new IllegalArgumentException("overlay property requires name=value: " + fields[i]);
            }
            Property property = state.getBlock().getStateDefinition().getProperty(assignment[0]);
            if (property == null) {
                throw new IllegalArgumentException("unknown overlay property: " + fields[i]);
            }
            state = state.setValue(property, (Comparable) property.getValue(assignment[1]).orElseThrow());
        }
        return state;
    }

    /** Optional direct spreader operations use the same real region and diff encoder as feature cases. */
    private static boolean placeCase(Feature feature, FeaturesCodec263.Scratch scratch, ChunkGenerator generator,
            Counting random, BlockPos pos, String action) {
        if (action.isEmpty() || action.equals("growth")) {
            return feature.place(scratch.region, generator, random, pos);
        }
        SculkVeinBlock vein = (SculkVeinBlock) net.minecraft.world.level.block.Blocks.SCULK_VEIN;
        MultifaceSpreader spreader = action.startsWith("same-space-") ? vein.getSameSpaceSpreader() : vein.getSpreader();
        BlockState state = scratch.region.getBlockState(pos);
        if (action.equals("same-space-all") || action.equals("vein-all")) {
            return spreader.spreadAll(state, scratch.region, pos, true) > 0;
        }
        String[] parts = action.split(":");
        if (parts[0].equals("same-space-random") || parts[0].equals("vein-random")) {
            return spreader.spreadFromFaceTowardRandomDirection(state, scratch.region, pos, Direction.valueOf(parts[1]), random, true).isPresent();
        }
        if (parts[0].equals("same-space-toward") || parts[0].equals("vein-toward")) {
            return spreader.spreadFromFaceTowardDirection(state, scratch.region, pos, Direction.valueOf(parts[1]), Direction.valueOf(parts[2]), true).isPresent();
        }
        throw new IllegalArgumentException("unknown synthetic action: " + action);
    }

    /** WorldgenRandom that counts its draws. */
    private static final class Counting extends WorldgenRandom {
        long draws;

        Counting(long seed) {
            super(new XoroshiroRandomSource(seed));
        }

        @Override
        public int next(int bits) {
            draws++;
            return super.next(bits);
        }
    }

    /** Decodes a standalone {@code GVAL} container (see {@code FeatureValueCodec263.encodeGval}). */
    static FeatureValueCodec263.Value decodeGval(byte[] bytes) {
        ByteBuffer b = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN);
        if (b.getInt() != 0x4c415647 /* "GVAL" little endian */ ) {
            throw new IllegalArgumentException("bad GVAL magic");
        }
        b.getShort();
        b.getShort();
        int n = b.getInt();
        String[] strings = new String[n];
        for (int i = 0; i < n; i++) {
            int len = b.getInt();
            byte[] s = new byte[len];
            b.get(s);
            strings[i] = new String(s, StandardCharsets.UTF_8);
        }
        return readValue(b, strings, 0);
    }

    private static FeatureValueCodec263.Value readValue(ByteBuffer b, String[] strings, int depth) {
        if (depth > 256) {
            throw new IllegalArgumentException("nesting");
        }
        int tag = b.get() & 0xff;
        switch (tag) {
            case 0:
                return FeatureValueCodec263.Value.nullValue();
            case 1:
                return FeatureValueCodec263.Value.bool(false);
            case 2:
                return FeatureValueCodec263.Value.bool(true);
            case 3:
                return FeatureValueCodec263.Value.i32(b.getInt());
            case 4:
                return FeatureValueCodec263.Value.i64(b.getLong());
            case 5:
                return FeatureValueCodec263.Value.f32(Float.intBitsToFloat(b.getInt()));
            case 6:
                return FeatureValueCodec263.Value.f64(Double.longBitsToDouble(b.getLong()));
            case 7:
                return FeatureValueCodec263.Value.string(strings[b.getInt()]);
            case 8: {
                int count = b.getInt();
                List<FeatureValueCodec263.Value> list = new ArrayList<>();
                for (int i = 0; i < count; i++) {
                    list.add(readValue(b, strings, depth + 1));
                }
                return FeatureValueCodec263.Value.list(list);
            }
            case 9: {
                int count = b.getInt();
                Map<String, FeatureValueCodec263.Value> map = new HashMap<>();
                for (int i = 0; i < count; i++) {
                    String key = strings[b.getInt()];
                    map.put(key, readValue(b, strings, depth + 1));
                }
                return FeatureValueCodec263.Value.map(map);
            }
            default:
                throw new IllegalArgumentException("value tag " + tag);
        }
    }

    private static byte[] unhex(String hex) {
        byte[] out = new byte[hex.length() / 2];
        for (int i = 0; i < out.length; i++) {
            out[i] = (byte) Integer.parseInt(hex.substring(2 * i, 2 * i + 2), 16);
        }
        return out;
    }

    static void run(ServerLevel level, ChunkGenerator generator) {
        String cases = System.getProperty("gaius.features.synth.cfg");
        String dir = System.getProperty("gaius.features.synth.frames");
        String out = System.getProperty("gaius.features.synth.out");
        if (dir == null || out == null) {
            throw new IllegalStateException("synth cfg mode requires gaius.features.synth.frames and gaius.features.synth.out");
        }
        DynamicOps<FeatureValueCodec263.Value> ops = level.registryAccess().createSerializationContext(FeatureValueCodec263.ops());
        try {
            List<String> lines = Files.readAllLines(Path.of(cases));
            Map<String, byte[]> frames = new HashMap<>();
            StringBuilder text = new StringBuilder();
            int ok = 0;
            int reject = 0;
            int thrown = 0;
            for (int i = 0; i < lines.size(); i++) {
                String[] f = lines.get(i).split("\t");
                byte[] bytes = frames.computeIfAbsent(f[0], name -> {
                    try {
                        return Files.readAllBytes(Path.of(dir, name));
                    } catch (IOException e) {
                        throw new IllegalStateException(e);
                    }
                });
                long seed = Long.parseLong(f[1]);
                BlockPos pos = new BlockPos(Integer.parseInt(f[2]), Integer.parseInt(f[3]), Integer.parseInt(f[4]));
                Feature feature;
                try {
                    FeatureValueCodec263.Value value = decodeGval(unhex(f[5]));
                    feature = Feature.DIRECT_CODEC.parse(ops, value).getOrThrow(m -> new IllegalArgumentException(m));
                } catch (RuntimeException e) {
                    text.append(i).append("\tREJECT\t-\t0\t").append(String.valueOf(e.getMessage()).replace('\t', ' ').replace('\n', ' ')).append("\n");
                    reject++;
                    continue;
                }
                FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                if (f.length > 7 && !f[7].isEmpty()) {
                    for (String entry : f[7].split(";")) {
                        String[] block = entry.split(",");
                        if (block.length < 4) {
                            throw new IllegalArgumentException("overlay entry requires x,y,z,block[,property=value...]: " + entry);
                        }
                        BlockPos overlayPos = new BlockPos(Integer.parseInt(block[0]), Integer.parseInt(block[1]), Integer.parseInt(block[2]));
                        scratch.region.setBlock(overlayPos, overlayState(block), 2);
                    }
                }
                Counting random = new Counting(seed);
                try {
                    boolean result = placeCase(feature, scratch, generator, random, pos, f.length > 8 ? f[8] : "");
                    byte[] diff = FeaturesCodec263.encodeDiff(scratch, random.draws, new FeaturesCodec263.DiffStats());
                    String canonical = FeaturesCompareKernel263.canonicalDiff(diff);
                    byte[] sha = MessageDigest.getInstance("SHA-256").digest(canonical.getBytes(StandardCharsets.UTF_8));
                    StringBuilder hex = new StringBuilder();
                    for (byte x : sha) {
                        hex.append(String.format("%02x", x & 0xff));
                    }
                    text.append(i).append("\tOK\t").append(result).append('\t').append(random.draws).append('\t').append(hex).append('\n');
                    ok++;
                } catch (RuntimeException | StackOverflowError | java.security.NoSuchAlgorithmException e) {
                    StackTraceElement[] st = e.getStackTrace();
                    StringBuilder wh = new StringBuilder();
                    for (int k = 0; k < Math.min(4, st.length); k++) {
                        wh.append(k == 0 ? "" : "<").append(st[k].getClassName().replaceAll("^.*\\.", "")).append('.').append(st[k].getMethodName()).append(':').append(st[k].getLineNumber());
                    }
                    String where = wh.toString();
                    text.append(i).append("\tTHROW\t").append(e.getClass().getSimpleName()).append('@').append(where).append('\t')
                            .append(random.draws).append("\t").append(String.valueOf(e.getMessage()).replace('\t', ' ').replace('\n', ' ')).append("\n");
                    thrown++;
                }
            }
            Files.writeString(Path.of(out), text, StandardCharsets.UTF_8);
            System.out.println("FEATURES_SYNTH_CFG cases=" + lines.size() + " ok=" + ok + " reject=" + reject + " throw=" + thrown + " out=" + out);
        } catch (IOException e) {
            throw new IllegalStateException(e);
        }
    }
}
