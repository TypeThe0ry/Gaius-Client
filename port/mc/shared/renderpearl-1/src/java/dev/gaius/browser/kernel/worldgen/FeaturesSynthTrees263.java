package dev.gaius.browser.kernel.worldgen;

import com.google.gson.JsonElement;
import com.google.gson.JsonParser;
import com.mojang.serialization.DynamicOps;
import com.mojang.serialization.JsonOps;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.levelgen.WorldgenRandom;
import net.minecraft.world.level.levelgen.XoroshiroRandomSource;
import net.minecraft.world.level.levelgen.feature.Feature;

/**
 * Synthetic tree cases of the WP5 kernel (JVM diagnostics only, {@code FEATURES_MODE=synth} with
 * {@code -Dgaius.features.synth.kind=trees}): configured feature JSON lines (tree, fallen_tree, huge mushrooms with trunk,
 * foliage, root placer, decorator and provider combinations that the overworld data does not contain) are decoded with the
 * vanilla codecs, re-encoded to typed GVAL values for the Rust kernel, and the real vanilla {@code Feature.place} runs at
 * several positions on the scratch region of saved snapshot frames. Per (frame, case, position) one line with the placement
 * result, the number of random draws and the SHA-256 of the canonical diff text, which the Rust kernel must reproduce.
 *
 * <p>Properties: {@code gaius.features.synth.frames} (directory of {@code *.fsn1} frames), {@code gaius.features.synth.out},
 * {@code gaius.features.synth.trees.cases} (one JSON object per line).
 * Output lines: {@code CASE <index> <GVAL hex>} and {@code RUN <frame> <index> <seed> <x> <y> <z> <result> <draws> <sha256>}
 * (a case the vanilla codec rejects is {@code BAD <index>}; a placement that throws is result {@code throws}).
 */
public final class FeaturesSynthTrees263 {
    private FeaturesSynthTrees263() {
    }

    private static boolean done;
    private static final int EVENT_CASE = Integer.getInteger("gaius.features.synth.trees.events", -1);

    private static final class Counting extends WorldgenRandom {
        long draws;
        StringBuilder events;

        Counting(long seed) {
            super(new XoroshiroRandomSource(seed));
        }

        @Override
        public int next(int bits) {
            draws++;
            int value = super.next(bits);
            if (events != null) {
                events.append("EV ").append(bits).append(' ').append(value).append('\n');
            }
            return value;
        }
    }

    private static String hex(byte[] bytes) {
        StringBuilder out = new StringBuilder(bytes.length * 2);
        for (byte b : bytes) {
            out.append(String.format("%02x", b & 0xff));
        }
        return out.toString();
    }

    public static synchronized void runOnce(ServerLevel level, ChunkGenerator generator) {
        if (done) {
            return;
        }
        done = true;
        String dir = System.getProperty("gaius.features.synth.frames");
        String out = System.getProperty("gaius.features.synth.out");
        String casesFile = System.getProperty("gaius.features.synth.trees.cases");
        if (dir == null || out == null || casesFile == null) {
            throw new IllegalStateException("tree synth requires gaius.features.synth.frames, .out and .trees.cases");
        }
        int positionsPerFrame = Integer.getInteger("gaius.features.synth.trees.positions", 4);
        try {
            List<Path> frames = new ArrayList<>();
            try (var stream = Files.list(Path.of(dir))) {
                stream.filter(p -> p.getFileName().toString().endsWith(".fsn1")).sorted().forEach(frames::add);
            }
            List<String> cases = Files.readAllLines(Path.of(casesFile));
            DynamicOps<JsonElement> json = level.registryAccess().createSerializationContext(JsonOps.INSTANCE);
            DynamicOps<FeatureValueCodec263.Value> typed = level.registryAccess().createSerializationContext(FeatureValueCodec263.ops());
            StringBuilder text = new StringBuilder();
            Feature[] features = new Feature[cases.size()];
            for (int i = 0; i < cases.size(); i++) {
                var parsed = Feature.DIRECT_CODEC.parse(json, JsonParser.parseString(cases.get(i)));
                if (parsed.result().isEmpty()) {
                    text.append("BAD ").append(i).append('\n');
                    continue;
                }
                features[i] = parsed.result().get();
                FeatureValueCodec263.Value value = FeatureValueCodec263.require(Feature.DIRECT_CODEC.encodeStart(typed, features[i]));
                text.append("CASE ").append(i).append(' ').append(hex(FeatureValueCodec263.encodeGval(value))).append('\n');
            }
            MessageDigest sha256 = MessageDigest.getInstance("SHA-256");
            int[][] offsets = {{8, 8}, {3, 12}, {13, 4}, {7, 1}, {1, 14}, {12, 12}, {5, 5}, {9, 2}};
            for (Path frame : frames) {
                byte[] bytes = Files.readAllBytes(frame);
                int cx = (bytes[5] & 0xff) | (bytes[6] & 0xff) << 8 | (bytes[7] & 0xff) << 16 | (bytes[8] & 0xff) << 24;
                int cz = (bytes[9] & 0xff) | (bytes[10] & 0xff) << 8 | (bytes[11] & 0xff) << 16 | (bytes[12] & 0xff) << 24;
                for (int i = 0; i < features.length; i++) {
                    if (features[i] == null) {
                        continue;
                    }
                    for (int p = 0; p < positionsPerFrame; p++) {
                        FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                        FeaturesCodec263.bindSyntheticRegionRandom(scratch);
                        long seed = 0x9e3779b97f4a7c15L * (i * 131L + p + 1) ^ cx * 31L + cz;
                        Counting random = new Counting(seed);
                        if (EVENT_CASE == i) {
                            random.events = new StringBuilder();
                        }
                        int x = cx * 16 + offsets[p % offsets.length][0];
                        int z = cz * 16 + offsets[p % offsets.length][1];
                        int y = scratch.region.getHeight(Heightmap.Types.OCEAN_FLOOR_WG, x, z);
                        if (p >= offsets.length) {
                            y += (p % 3) - 1;
                        }
                        BlockPos pos = new BlockPos(x, y, z);
                        String result;
                        try {
                            result = Boolean.toString(features[i].place(scratch.region, generator, random, pos));
                        } catch (RuntimeException e) {
                            result = "throws";
                        }
                        String digest = "-";
                        if (!result.equals("throws")) {
                            byte[] diff = FeaturesCodec263.encodeDiff(scratch, random.draws, new FeaturesCodec263.DiffStats());
                            String canonical = FeaturesCompareKernel263.canonicalDiff(diff);
                            digest = hex(sha256.digest(canonical.getBytes(StandardCharsets.UTF_8)));
                            if (random.events != null) {
                                java.nio.file.Files.writeString(Path.of(out + ".canon-" + frame.getFileName() + "-" + p), canonical, StandardCharsets.UTF_8);
                            }
                        }
                        text.append("RUN ").append(frame.getFileName()).append(' ').append(i).append(' ').append(seed).append(' ')
                                .append(pos.getX()).append(' ').append(pos.getY()).append(' ').append(pos.getZ()).append(' ')
                                .append(result).append(' ').append(random.draws).append(' ').append(digest).append('\n');
                        if (random.events != null) {
                            text.append(random.events);
                        }
                    }
                }
            }
            Files.writeString(Path.of(out), text, StandardCharsets.UTF_8);
            System.out.println("FEATURES_SYNTH_TREES lines=" + text.chars().filter(ch -> ch == '\n').count() + " out=" + out);
        } catch (IOException | java.security.NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }
}
