package dev.gaius.browser.kernel.worldgen;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.List;
import java.util.Random;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.levelgen.feature.Feature;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.levelgen.WorldgenRandom;
import net.minecraft.world.level.levelgen.XoroshiroRandomSource;
import net.minecraft.world.level.levelgen.feature.SculkPatchFeature;

/**
 * Synthetic sculk cases (JVM diagnostics only, {@code FEATURES_MODE=synth-sculk}): the real vanilla {@code SculkPatchFeature.place}
 * (and with it {@code SculkSpreader}, {@code ChargeCursor}, {@code SculkBlock}, {@code SculkVeinBlock}, {@code MultifaceSpreader})
 * with random {@code SculkPatchConfiguration} values and positions, run on the scratch region of saved snapshot frames. Per frame
 * and scenario a chain of placements runs on the same region (later placements see the sculk the earlier ones made); per
 * placement one line carries the configuration, the position, the result ({@code true}, {@code false} or {@code throws}), the
 * number of random draws and the SHA-256 of the canonical diff text of everything written so far, which the Rust kernel must reproduce.
 *
 * <p>Properties: {@code gaius.features.synth.frames} (directory of {@code *.fsn1} frames), {@code gaius.features.synth.out},
 * {@code gaius.features.synth.sculk.scenarios} (scenarios per frame, default 16), {@code .steps} (placements per scenario, 4),
 * {@code .features} (scenarios per frame of the registry features {@code sculk_patch_deep_dark} and {@code sculk_patch_ancient_city}, written to
 * {@code <out>.features}; default 0), {@code .seed} (base seed, default 1), {@code .wild} (percent of positions anywhere in the 3x3 window, default 10), {@code .max}
 * (1 = bound the configuration to the data pack's ranges only; default 0 = the whole codec range), {@code .math} ({@code strict}
 * runs {@code StrictMath.log1p} checks only), {@code .tagSwap} (1 = add deepslate-variant region writes; default 0).
 */
public final class FeaturesSynthSculk263 {
    private FeaturesSynthSculk263() {
    }

    private static boolean done;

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

    private static int intProp(String name, int def) {
        String v = System.getProperty(name);
        return v == null ? def : Integer.parseInt(v);
    }

    public static synchronized void runOnce(ServerLevel level, ChunkGenerator generator) {
        if (done) {
            return;
        }
        done = true;
        String dir = System.getProperty("gaius.features.synth.frames");
        String out = System.getProperty("gaius.features.synth.out");
        if (dir == null || out == null) {
            throw new IllegalStateException("synth-sculk mode requires gaius.features.synth.frames and gaius.features.synth.out");
        }
        int scenarios = intProp("gaius.features.synth.sculk.scenarios", 16);
        int steps = intProp("gaius.features.synth.sculk.steps", 4);
        long baseSeed = intProp("gaius.features.synth.sculk.seed", 1);
        int wild = intProp("gaius.features.synth.sculk.wild", 10);
        boolean dataRanges = intProp("gaius.features.synth.sculk.max", 0) == 1;
        boolean tagSwap = intProp("gaius.features.synth.sculk.tagSwap", 0) == 1;
        try {
            List<Path> frames = new ArrayList<>();
            try (var stream = Files.list(Path.of(dir))) {
                stream.filter(p -> p.getFileName().toString().endsWith(".fsn1")).sorted().forEach(frames::add);
            }
            StringBuilder text = new StringBuilder();
            long lines = 0;
            long throwsCount = 0;
            long trueCount = 0;
            for (Path frame : frames) {
                byte[] bytes = Files.readAllBytes(frame);
                int cx = (bytes[5] & 0xff) | (bytes[6] & 0xff) << 8 | (bytes[7] & 0xff) << 16 | (bytes[8] & 0xff) << 24;
                int cz = (bytes[9] & 0xff) | (bytes[10] & 0xff) << 8 | (bytes[11] & 0xff) << 16 | (bytes[12] & 0xff) << 24;
                for (int sc = 0; sc < scenarios; sc++) {
                    Random pick = new Random(baseSeed * 1_000_003L + frame.getFileName().toString().hashCode() * 31L + sc);
                    FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                    for (int step = 0; step < steps; step++) {
                        int charge;
                        int amount;
                        int attempts;
                        int growth;
                        int spread;
                        if (dataRanges) {
                            charge = 10;
                            amount = 32;
                            attempts = 64;
                            growth = 0;
                            spread = 1;
                        } else {
                            // the whole codec range, skewed to small values so that most cases are cheap
                            charge = 1 + pick.nextInt(pick.nextBoolean() ? 32 : 6);
                            amount = 1 + pick.nextInt(pick.nextInt(4) == 0 ? 500 : 64);
                            attempts = 1 + pick.nextInt(pick.nextBoolean() ? 64 : 12);
                            growth = pick.nextInt(pick.nextInt(3) == 0 ? 9 : 3);
                            spread = pick.nextInt(pick.nextInt(3) == 0 ? 9 : 4);
                        }
                        BlockPos pos = choosePos(scratch, pick, cx, cz, wild);
                        // Explicit tag-swap scenarios add a region write before each placement.
                        // Its coordinates travel with the result so Rust reproduces both the
                        // voxel and the heightmap/post-processing side effects.
                        String overlay = switch (sc % 3) {
                            case 0 -> "minecraft:polished_deepslate";
                            case 1 -> "minecraft:deepslate_bricks";
                            default -> "minecraft:obsidian";
                        };
                        BlockPos overlayPos = new BlockPos(pos.getX(), Math.max(-63, pos.getY() - 1), pos.getZ());
                        if (tagSwap) {
                            scratch.region.setBlock(overlayPos, BuiltInRegistries.BLOCK.get(Identifier.parse(overlay)).orElseThrow().value().defaultBlockState(), 2);
                        }
                        long seed = pick.nextLong();
                        SculkPatchFeature feature = new SculkPatchFeature(charge, amount, attempts, growth, spread);
                        Counting random = new Counting(seed);
                        String result;
                        try {
                            result = Boolean.toString(feature.place(scratch.region, generator, random, pos));
                        } catch (RuntimeException e) {
                            result = "throws";
                        }
                        byte[] diff = FeaturesCodec263.encodeDiff(scratch, random.draws, new FeaturesCodec263.DiffStats());
                        String canonical = FeaturesCompareKernel263.canonicalDiff(diff);
                        byte[] sha = MessageDigest.getInstance("SHA-256").digest(canonical.getBytes(StandardCharsets.UTF_8));
                        StringBuilder hex = new StringBuilder();
                        for (byte b : sha) {
                            hex.append(String.format("%02x", b & 0xff));
                        }
                        text.append(frame.getFileName()).append(' ').append(sc).append(' ').append(step).append(' ')
                                .append(charge).append(' ').append(amount).append(' ').append(attempts).append(' ')
                                .append(growth).append(' ').append(spread).append(' ').append(seed).append(' ')
                                .append(pos.getX()).append(' ').append(pos.getY()).append(' ').append(pos.getZ()).append(' ')
                                .append(result).append(' ').append(random.draws).append(' ').append(hex);
                        if (tagSwap) {
                            text.append(' ').append(overlay).append(' ').append(overlayPos.getX()).append(' ').append(overlayPos.getY()).append(' ').append(overlayPos.getZ());
                        }
                        text.append('\n');
                        lines++;
                        if (result.equals("throws")) {
                            throwsCount++;
                            // the region is in an undefined state after a throw (partial writes): stop the chain
                            break;
                        }
                        if (result.equals("true")) {
                            trueCount++;
                        }
                    }
                }
            }
            // the registry features around the patch: the deep dark sequence (patch, then catalyst) and the ancient city overlay
            // (patch, then catalyst or shrieker), as vanilla runs them from the data pack
            int featureScenarios = intProp("gaius.features.synth.sculk.features", 0);
            StringBuilder featureText = new StringBuilder();
            String[] names = {"sculk_patch_deep_dark", "sculk_patch_ancient_city"};
            for (Path frame : frames) {
                if (featureScenarios == 0) {
                    break;
                }
                byte[] bytes = Files.readAllBytes(frame);
                int cx = (bytes[5] & 0xff) | (bytes[6] & 0xff) << 8 | (bytes[7] & 0xff) << 16 | (bytes[8] & 0xff) << 24;
                int cz = (bytes[9] & 0xff) | (bytes[10] & 0xff) << 8 | (bytes[11] & 0xff) << 16 | (bytes[12] & 0xff) << 24;
                for (int sc = 0; sc < featureScenarios; sc++) {
                    Random pick = new Random(baseSeed * 7_000_003L + frame.getFileName().toString().hashCode() * 17L + sc);
                    FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                    for (int step = 0; step < steps; step++) {
                        String name = names[pick.nextInt(names.length)];
                        Feature feature = level.registryAccess().lookupOrThrow(Registries.FEATURE)
                                .getOrThrow(ResourceKey.create(Registries.FEATURE, Identifier.withDefaultNamespace(name))).value();
                        BlockPos pos = choosePos(scratch, pick, cx, cz, wild);
                        long seed = pick.nextLong();
                        Counting random = new Counting(seed);
                        String result;
                        try {
                            result = Boolean.toString(feature.place(scratch.region, generator, random, pos));
                        } catch (RuntimeException e) {
                            result = "throws";
                        }
                        byte[] diff = FeaturesCodec263.encodeDiff(scratch, random.draws, new FeaturesCodec263.DiffStats());
                        String canonical = FeaturesCompareKernel263.canonicalDiff(diff);
                        byte[] sha = MessageDigest.getInstance("SHA-256").digest(canonical.getBytes(StandardCharsets.UTF_8));
                        StringBuilder hex = new StringBuilder();
                        for (byte b : sha) {
                            hex.append(String.format("%02x", b & 0xff));
                        }
                        featureText.append(frame.getFileName()).append(' ').append(sc).append(' ').append(step).append(' ').append(name).append(' ')
                                .append(seed).append(' ').append(pos.getX()).append(' ').append(pos.getY()).append(' ').append(pos.getZ()).append(' ')
                                .append(result).append(' ').append(random.draws).append(' ').append(hex).append('\n');
                        if (result.equals("throws")) {
                            break;
                        }
                    }
                }
            }
            if (featureScenarios > 0) {
                Files.writeString(Path.of(out + ".features"), featureText, StandardCharsets.UTF_8);
            }
            Files.writeString(Path.of(out), text, StandardCharsets.UTF_8);
            System.out.println("FEATURES_SYNTH_SCULK lines=" + lines + " true=" + trueCount + " throws=" + throwsCount + " out=" + out);
        } catch (IOException | java.security.NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }

    /** A position the patch can start from most of the time: air or sculk next to a full block in the centre chunk. */
    private static BlockPos choosePos(FeaturesCodec263.Scratch scratch, Random pick, int cx, int cz, int wildPercent) {
        boolean wild = pick.nextInt(100) < wildPercent;
        BlockPos last = BlockPos.ZERO;
        for (int attempt = 0; attempt < 60; attempt++) {
            int x = cx * 16 + (wild ? pick.nextInt(48) - 16 : pick.nextInt(16));
            int z = cz * 16 + (wild ? pick.nextInt(48) - 16 : pick.nextInt(16));
            int y = -64 + pick.nextInt(110);
            BlockPos pos = new BlockPos(x, y, z);
            last = pos;
            if (wild) {
                return pos;
            }
            BlockState state = scratch.region.getBlockState(pos);
            if (state.isAir() || state.getBlock() instanceof net.minecraft.world.level.block.SculkBehaviour) {
                for (Direction d : Direction.values()) {
                    BlockPos n = pos.relative(d);
                    if (scratch.region.getBlockState(n).isCollisionShapeFullBlock(scratch.region, n)) {
                        return pos;
                    }
                }
            }
        }
        return last;
    }
}
