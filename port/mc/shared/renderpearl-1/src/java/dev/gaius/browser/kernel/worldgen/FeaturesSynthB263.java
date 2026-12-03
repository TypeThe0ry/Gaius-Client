package dev.gaius.browser.kernel.worldgen;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.levelgen.WorldgenRandom;
import net.minecraft.world.level.levelgen.XoroshiroRandomSource;
import net.minecraft.world.level.levelgen.feature.Feature;

/**
 * Typed-configuration synthetic cases of the WP6 fork B vegetation features (JVM diagnostics only,
 * {@code FEATURES_MODE=synth} with {@code -Dgaius.features.synthb.cases}): every case is a feature configuration as a
 * standalone {@code GVAL} value (written by the Rust generator with exact numeric widths), a saved snapshot frame, a
 * position and a seed. The configuration is parsed with the vanilla {@code Feature.DIRECT_CODEC}; a rejected
 * configuration is reported as {@code REJECT}, an exception inside {@code Feature.place} as {@code THROWS}. Otherwise the
 * line carries the result, the number of random draws and the SHA-256 of the canonical diff text, which the Rust kernel
 * must reproduce.
 *
 * <p>Properties: {@code gaius.features.synthb.cases} (file; one case per line:
 * {@code <frame file> <seed> <x> <y> <z> <gval file>}, the gval files next to it), {@code gaius.features.synthb.frames}
 * (directory of the frames) and {@code gaius.features.synthb.out}.
 */
public final class FeaturesSynthB263 {
    private FeaturesSynthB263() {
    }

    private static boolean done;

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

    /** Decodes a standalone GVAL container (see {@code features/value.rs}). */
    static FeatureValueCodec263.Value decodeGval(byte[] bytes) {
        ByteBuffer b = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN);
        if (b.getInt() != 0x4c415647 /* "GVAL" little endian */) {
            throw new IllegalArgumentException("bad GVAL magic");
        }
        if (b.getShort() != 1 || b.getShort() != 0) {
            throw new IllegalArgumentException("bad GVAL header");
        }
        int count = b.getInt();
        List<String> strings = new ArrayList<>(count);
        for (int i = 0; i < count; i++) {
            int len = b.getInt();
            byte[] raw = new byte[len];
            b.get(raw);
            strings.add(new String(raw, StandardCharsets.UTF_8));
        }
        return readValue(b, strings);
    }

    private static FeatureValueCodec263.Value readValue(ByteBuffer b, List<String> strings) {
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
                return FeatureValueCodec263.Value.string(strings.get(b.getInt()));
            case 8: {
                int n = b.getInt();
                List<FeatureValueCodec263.Value> items = new ArrayList<>(n);
                for (int i = 0; i < n; i++) {
                    items.add(readValue(b, strings));
                }
                return FeatureValueCodec263.Value.list(items);
            }
            case 9: {
                int n = b.getInt();
                Map<String, FeatureValueCodec263.Value> map = new LinkedHashMap<>();
                for (int i = 0; i < n; i++) {
                    String key = strings.get(b.getInt());
                    map.put(key, readValue(b, strings));
                }
                return FeatureValueCodec263.Value.map(map);
            }
            default:
                throw new IllegalArgumentException("bad GVAL tag " + tag);
        }
    }

    public static synchronized void runOnce(ServerLevel level, ChunkGenerator generator) {
        if (done) {
            return;
        }
        done = true;
        String cases = System.getProperty("gaius.features.synthb.cases");
        String frames = System.getProperty("gaius.features.synthb.frames");
        String out = System.getProperty("gaius.features.synthb.out");
        if (cases == null || frames == null || out == null) {
            throw new IllegalStateException("synthb needs gaius.features.synthb.cases, .frames and .out");
        }
        try {
            var ops = level.registryAccess().createSerializationContext(FeatureValueCodec263.ops());
            Path casesPath = Path.of(cases);
            StringBuilder text = new StringBuilder();
            int index = 0;
            Map<String, byte[]> frameCache = new LinkedHashMap<>();
            for (String line : Files.readAllLines(casesPath, StandardCharsets.UTF_8)) {
                if (line.isBlank()) {
                    continue;
                }
                String[] p = line.split(" ");
                byte[] frame = frameCache.computeIfAbsent(p[0], name -> {
                    try {
                        return Files.readAllBytes(Path.of(frames, name));
                    } catch (IOException e) {
                        throw new IllegalStateException(e);
                    }
                });
                long seed = Long.parseLong(p[1]);
                BlockPos pos = new BlockPos(Integer.parseInt(p[2]), Integer.parseInt(p[3]), Integer.parseInt(p[4]));
                text.append(index++).append(' ').append(p[0]).append(' ');
                List<Feature> features = new ArrayList<>();
                try {
                    FeatureValueCodec263.Value value = decodeGval(Files.readAllBytes(casesPath.resolveSibling(p[5])));
                    // a list is a sequence of features placed one after the other with the same random source (the
                    // pending gaussian of one feature is seen by the next)
                    List<FeatureValueCodec263.Value> parts = value.kind() == FeatureValueCodec263.Value.Kind.LIST
                            ? value.listValue() : List.of(value);
                    boolean rejected = false;
                    for (FeatureValueCodec263.Value part : parts) {
                        var parsed = Feature.DIRECT_CODEC.parse(ops, part);
                        if (parsed.result().isEmpty()) {
                            rejected = true;
                            break;
                        }
                        features.add(parsed.result().get());
                    }
                    if (rejected) {
                        text.append("REJECT 0 -\n");
                        continue;
                    }
                } catch (RuntimeException e) {
                    text.append("REJECT 0 -\n");
                    continue;
                }
                FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, frame, null);
                Counting random = new Counting(seed);
                StringBuilder results = new StringBuilder();
                try {
                    for (Feature feature : features) {
                        if (results.length() > 0) {
                            results.append('+');
                        }
                        results.append(feature.place(scratch.region, generator, random, pos));
                    }
                } catch (RuntimeException e) {
                    text.append("THROWS ").append(random.draws).append(" -\n");
                    continue;
                }
                String result = results.toString();
                byte[] diff = FeaturesCodec263.encodeDiff(scratch, random.draws, new FeaturesCodec263.DiffStats());
                String canonical = FeaturesCompareKernel263.canonicalDiff(diff);
                byte[] sha = MessageDigest.getInstance("SHA-256").digest(canonical.getBytes(StandardCharsets.UTF_8));
                StringBuilder hex = new StringBuilder();
                for (byte x : sha) {
                    hex.append(String.format("%02x", x & 0xff));
                }
                text.append(result).append(' ').append(random.draws).append(' ').append(hex).append('\n');
            }
            Files.writeString(Path.of(out), text, StandardCharsets.UTF_8);
            System.out.println("FEATURES_SYNTHB lines=" + index + " out=" + out);
        } catch (IOException | java.security.NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }
}
