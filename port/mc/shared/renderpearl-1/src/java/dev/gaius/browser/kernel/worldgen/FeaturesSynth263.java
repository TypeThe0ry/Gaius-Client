package dev.gaius.browser.kernel.worldgen;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.BlockTags;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.material.Fluids;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.levelgen.WorldgenRandom;
import net.minecraft.world.level.levelgen.XoroshiroRandomSource;
import net.minecraft.world.level.levelgen.feature.BlockReplacement;
import net.minecraft.world.level.levelgen.feature.Feature;
import net.minecraft.world.level.levelgen.feature.OreFeature;
import net.minecraft.world.level.levelgen.feature.ScatteredOreFeature;
import net.minecraft.world.level.levelgen.structure.templatesystem.TagMatchTest;

/**
 * Synthetic feature cases of the WP4 slice (JVM diagnostics only, {@code FEATURES_MODE=synth}): the real vanilla {@code Feature.place}
 * of {@code OreFeature} and {@code ScatteredOreFeature} with configurations that the overworld data does not contain (every size
 * and discard chance of the case list), run on the scratch region of saved snapshot frames. Per (frame, case, position) one
 * line with the placement result, the number of random draws and the SHA-256 of the canonical diff text, which the Rust
 * kernel must reproduce.
 *
 * <p>Properties: {@code gaius.features.synth.frames} (directory of {@code *.fsn1} frames) and {@code gaius.features.synth.out}.
 */
public final class FeaturesSynth263 {
    private FeaturesSynth263() {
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

    /** Case list: {@code kind-size-discard}. */
    static final int[] SIZES = {1, 2, 3, 9, 33, 64};
    static final float[] DISCARDS = {0.0f, 0.3f, 0.5f, 1.0f};
    static final int[] SCATTERED_SIZES = {1, 7, 20};
    static final float[] SCATTERED_DISCARDS = {0.0f, 0.5f, 1.0f};

    private static Feature build(String kind, int size, float discard) {
        List<BlockReplacement> targets = List.of(
                BlockReplacement.replace(new TagMatchTest(BlockTags.STONE_ORE_REPLACEABLES), Blocks.IRON_ORE.defaultBlockState()),
                BlockReplacement.replace(new TagMatchTest(BlockTags.DEEPSLATE_ORE_REPLACEABLES), Blocks.DEEPSLATE_IRON_ORE.defaultBlockState()));
        return kind.equals("ore") ? new OreFeature(targets, size, discard) : new ScatteredOreFeature(targets, size, discard);
    }

    public static synchronized void runOnce(ServerLevel level, ChunkGenerator generator) {
        if (done) {
            return;
        }
        done = true;
        if (System.getProperty("gaius.features.synth.light") != null) {
            FeaturesSynthProbe263.lightProbe(level, generator);
            return;
        }
        if (System.getProperty("gaius.features.synth.cfg") != null) {
            FeaturesSynthCfg263.run(level, generator);
            return;
        }
        if (System.getProperty("gaius.features.synth.audit") != null) {
            runAudit(level, generator);
            return;
        }
        String dir = System.getProperty("gaius.features.synth.frames");
        String out = System.getProperty("gaius.features.synth.out");
        if (dir == null || out == null) {
            throw new IllegalStateException("synth mode requires gaius.features.synth.frames and gaius.features.synth.out");
        }
        try {
            List<Path> frames = new ArrayList<>();
            try (var stream = Files.list(Path.of(dir))) {
                stream.filter(p -> p.getFileName().toString().endsWith(".fsn1")).sorted().forEach(frames::add);
            }
            StringBuilder text = new StringBuilder();
            int[][] offsets = {{0, -50, 0}, {7, -20, 8}, {15, 0, 15}, {3, 20, 12}, {12, 40, 3}, {8, 62, 8}, {1, 64, 14}, {14, 70, 1}, {8, 30, 8}, {0, 10, 15}, {15, -60, 0}, {5, 55, 10}};
            for (Path frame : frames) {
                byte[] bytes = Files.readAllBytes(frame);
                int cx = (bytes[5] & 0xff) | (bytes[6] & 0xff) << 8 | (bytes[7] & 0xff) << 16 | (bytes[8] & 0xff) << 24;
                int cz = (bytes[9] & 0xff) | (bytes[10] & 0xff) << 8 | (bytes[11] & 0xff) << 16 | (bytes[12] & 0xff) << 24;
                List<Object[]> cases = new ArrayList<>();
                for (int size : SIZES) {
                    for (float discard : DISCARDS) {
                        cases.add(new Object[] {"ore", size, discard});
                    }
                }
                for (int size : SCATTERED_SIZES) {
                    for (float discard : SCATTERED_DISCARDS) {
                        cases.add(new Object[] {"scattered_ore", size, discard});
                    }
                }
                int caseIndex = 0;
                for (Object[] c : cases) {
                    String kind = (String) c[0];
                    int size = (Integer) c[1];
                    float discard = (Float) c[2];
                    Feature feature = build(kind, size, discard);
                    for (int p = 0; p < offsets.length; p++) {
                        FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                        long seed = 0x9e3779b97f4a7c15L * (caseIndex * 131L + p + 1) ^ cx * 31L + cz;
                        Counting random = new Counting(seed);
                        BlockPos pos = new BlockPos(cx * 16 + offsets[p][0], offsets[p][1], cz * 16 + offsets[p][2]);
                        boolean result = feature.place(scratch.region, generator, random, pos);
                        byte[] diff = FeaturesCodec263.encodeDiff(scratch, random.draws, new FeaturesCodec263.DiffStats());
                        String canonical = FeaturesCompareKernel263.canonicalDiff(diff);
                        byte[] sha = MessageDigest.getInstance("SHA-256").digest(canonical.getBytes(StandardCharsets.UTF_8));
                        StringBuilder hex = new StringBuilder();
                        for (byte b : sha) {
                            hex.append(String.format("%02x", b & 0xff));
                        }
                        text.append(frame.getFileName()).append(' ').append(kind).append(' ').append(size).append(' ').append(discard).append(' ')
                                .append(seed).append(' ').append(pos.getX()).append(' ').append(pos.getY()).append(' ').append(pos.getZ()).append(' ')
                                .append(result).append(' ').append(random.draws).append(' ').append(hex).append('\n');
                    }
                    caseIndex++;
                }
            }
            // region write sequences: heightmap update / scan down, post-process marks, block entity markers, fluid ticks
            int[][] columns = {{0, 0}, {5, 7}, {15, 15}, {8, 2}, {1, 13}, {12, 9}, {3, 3}, {14, 5}, {-3, 5}, {17, 20}};
            BlockState[] states = {Blocks.STONE.defaultBlockState(), Blocks.WATER.defaultBlockState(), Blocks.OAK_LEAVES.defaultBlockState(),
                    Blocks.BROWN_MUSHROOM.defaultBlockState(), Blocks.SOUL_SAND.defaultBlockState(), Blocks.MAGMA_BLOCK.defaultBlockState(),
                    Blocks.CHEST.defaultBlockState(), Blocks.AIR.defaultBlockState(), Blocks.AIR.defaultBlockState(), Blocks.AIR.defaultBlockState(),
                    Blocks.GLASS.defaultBlockState(), Blocks.AIR.defaultBlockState()};
            int[] dy = {2, 0, -1, 1, 0, -1, -2, 0, 2, -1, 3, 3};
            int[] flags = {2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 18, 2};
            for (Path frame : frames) {
                byte[] bytes = Files.readAllBytes(frame);
                int cx = (bytes[5] & 0xff) | (bytes[6] & 0xff) << 8 | (bytes[7] & 0xff) << 16 | (bytes[8] & 0xff) << 24;
                int cz = (bytes[9] & 0xff) | (bytes[10] & 0xff) << 8 | (bytes[11] & 0xff) << 16 | (bytes[12] & 0xff) << 24;
                for (int[] column : columns) {
                    FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                    int x = cx * 16 + column[0];
                    int z = cz * 16 + column[1];
                    int top = scratch.region.getHeight(Heightmap.Types.OCEAN_FLOOR_WG, x, z);
                    for (int i = 0; i < states.length; i++) {
                        scratch.region.setBlock(new BlockPos(x, top + dy[i], z), states[i], flags[i]);
                    }
                    scratch.region.scheduleTick(new BlockPos(x, top - 4, z), Fluids.WATER, 0);
                    scratch.region.scheduleTick(new BlockPos(x, top - 4, z), Fluids.WATER, 0);
                    byte[] diff = FeaturesCodec263.encodeDiff(scratch, 0, new FeaturesCodec263.DiffStats());
                    String canonical = FeaturesCompareKernel263.canonicalDiff(diff);
                    byte[] sha = MessageDigest.getInstance("SHA-256").digest(canonical.getBytes(StandardCharsets.UTF_8));
                    StringBuilder hex = new StringBuilder();
                    for (byte b : sha) {
                        hex.append(String.format("%02x", b & 0xff));
                    }
                    text.append(frame.getFileName()).append(" setblock ").append(column[0]).append(' ').append(column[1]).append(' ').append(top)
                            .append(' ').append(hex).append('\n');
                }
            }
            Files.writeString(Path.of(out), text, StandardCharsets.UTF_8);
            System.out.println("FEATURES_SYNTH lines=" + text.chars().filter(ch -> ch == '\n').count() + " out=" + out);
        } catch (IOException | java.security.NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }

    // ------------------------------------------------------------------ audit (independent parameters)
    private static long lcg;

    private static int below(int n) {
        lcg = lcg * 6364136223846793005L + 1442695040888963407L;
        return (int) ((lcg >>> 33) % n);
    }

    private static String sha(String canonical) throws java.security.NoSuchAlgorithmException {
        byte[] sha = MessageDigest.getInstance("SHA-256").digest(canonical.getBytes(StandardCharsets.UTF_8));
        StringBuilder hex = new StringBuilder();
        for (byte b : sha) {
            hex.append(String.format("%02x", b & 0xff));
        }
        return hex.toString();
    }

    /** Extract the write count/hash from the one segment emitted by a synthetic write trace. */
    private static String[] traceWriteSummary(FeaturesTrace263 trace) {
        String[] lines = trace.text().split("\\n");
        for (String line : lines) {
            if (line.startsWith("F ")) {
                String[] p = line.split(" ");
                return new String[] {p[6], p[7]};
            }
        }
        return new String[] {"0", "cbf29ce484222325"};
    }

    private static String stateText(BlockState st) {
        return net.minecraft.core.registries.BuiltInRegistries.BLOCK.getKey(st.getBlock()) + "{"
                + st.getValues().map(Object::toString).collect(java.util.stream.Collectors.joining(",")) + "}";
    }

    /** Other sizes / discards / positions than the committed set, spring cases, and random region write sequences. */
    static void runAudit(ServerLevel level, ChunkGenerator generator) {
        String dir = System.getProperty("gaius.features.synth.frames");
        String out = System.getProperty("gaius.features.synth.out");
        lcg = Long.getLong("gaius.features.synth.audit.seed", 12345L);
        try {
            List<Path> frames = new ArrayList<>();
            try (var stream = Files.list(Path.of(dir))) {
                stream.filter(p -> p.getFileName().toString().endsWith(".fsn1")).sorted().forEach(frames::add);
            }
            StringBuilder text = new StringBuilder();
            int[] sizes = {4, 5, 6, 10, 17, 25, 40, 48, 56, 63};
            float[] discards = {0.1f, 0.25f, 0.7f, 0.9f, 0.05f};
            int[] scatteredSizes = {2, 3, 5, 10, 14, 30, 64};
            float[] scatteredDiscards = {0.2f, 0.8f, 0.0f};
            Block[] springValid = {Blocks.STONE, Blocks.DEEPSLATE, Blocks.DIRT, Blocks.GRAVEL, Blocks.SAND, Blocks.GRANITE, Blocks.DIORITE, Blocks.ANDESITE, Blocks.TUFF, Blocks.SANDSTONE};
            for (Path frame : frames) {
                byte[] bytes = Files.readAllBytes(frame);
                int cx = (bytes[5] & 0xff) | (bytes[6] & 0xff) << 8 | (bytes[7] & 0xff) << 16 | (bytes[8] & 0xff) << 24;
                int cz = (bytes[9] & 0xff) | (bytes[10] & 0xff) << 8 | (bytes[11] & 0xff) << 16 | (bytes[12] & 0xff) << 24;
                List<Object[]> cases = new ArrayList<>();
                for (int size : sizes) {
                    cases.add(new Object[] {"ore", size, discards[below(discards.length)]});
                }
                for (int size : scatteredSizes) {
                    cases.add(new Object[] {"scattered_ore", size, scatteredDiscards[below(scatteredDiscards.length)]});
                }
                for (Object[] c : cases) {
                    String kind = (String) c[0];
                    int size = (Integer) c[1];
                    float discard = (Float) c[2];
                    Feature feature = build(kind, size, discard);
                    for (int p = 0; p < 9; p++) {
                        FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                        long seed = ((long) below(1 << 30) << 20) ^ below(1 << 20) ^ 0x5bd1e995L * (p + 1);
                        Counting random = new Counting(seed);
                        int px = below(40) - 12, py = below(300) - 80, pz = below(40) - 12;
                        BlockPos pos = new BlockPos(cx * 16 + px, py, cz * 16 + pz);
                        boolean result;
                        try {
                            result = feature.place(scratch.region, generator, random, pos);
                        } catch (RuntimeException e) {
                            text.append(frame.getFileName()).append(' ').append(kind).append(' ').append(size).append(' ').append(discard).append(' ').append(seed).append(' ').append(pos.getX()).append(' ').append(pos.getY()).append(' ').append(pos.getZ()).append(" EXC\n");
                            continue;
                        }
                        byte[] diff = FeaturesCodec263.encodeDiff(scratch, random.draws, new FeaturesCodec263.DiffStats());
                        text.append(frame.getFileName()).append(' ').append(kind).append(' ').append(size).append(' ').append(discard).append(' ')
                                .append(seed).append(' ').append(pos.getX()).append(' ').append(pos.getY()).append(' ').append(pos.getZ()).append(' ')
                                .append(result).append(' ').append(random.draws).append(' ').append(sha(FeaturesCompareKernel263.canonicalDiff(diff))).append('\n');
                    }
                }
                // spring cases
                for (int c = 0; c < 40; c++) {
                    boolean lava = below(2) == 0;
                    boolean needBelow = below(3) != 0;
                    int rock = below(6);
                    int hole = below(4);
                    int nvalid = 1 + below(springValid.length);
                    StringBuilder names = new StringBuilder();
                    Block[] valid = new Block[nvalid];
                    for (int i = 0; i < nvalid; i++) {
                        valid[i] = springValid[(i + c) % springValid.length];
                        names.append(i == 0 ? "" : ",").append(net.minecraft.core.registries.BuiltInRegistries.BLOCK.getKey(valid[i]));
                    }
                    var set = net.minecraft.core.HolderSet.direct(Block::builtInRegistryHolder, valid);
                    var fluid = lava ? Fluids.LAVA.defaultFluidState() : Fluids.WATER.defaultFluidState();
                    Feature feature = new net.minecraft.world.level.levelgen.feature.SpringFeature(fluid, needBelow, rock, hole, set);
                    for (int p = 0; p < 20; p++) {
                        FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                        long seed = below(1 << 30);
                        Counting random = new Counting(seed);
                        int px = below(16), pz = below(16);
                        int top = scratch.region.getHeight(Heightmap.Types.OCEAN_FLOOR_WG, cx * 16 + px, cz * 16 + pz);
                        int py = p < 8 ? Math.max(-60, top - 1 - below(40)) : below(140) - 63;
                        BlockPos pos = new BlockPos(cx * 16 + px, py, cz * 16 + pz);
                        boolean result;
                        try {
                            result = feature.place(scratch.region, generator, random, pos);
                        } catch (RuntimeException e) {
                            text.append(frame.getFileName()).append(" spring ").append(lava ? "lava" : "water").append(' ').append(needBelow ? 1 : 0).append(' ').append(rock).append(' ').append(hole).append(' ').append(names).append(' ').append(seed).append(' ').append(pos.getX()).append(' ').append(pos.getY()).append(' ').append(pos.getZ()).append(" EXC\n");
                            continue;
                        }
                        byte[] diff = FeaturesCodec263.encodeDiff(scratch, random.draws, new FeaturesCodec263.DiffStats());
                        text.append(frame.getFileName()).append(" spring ").append(lava ? "lava" : "water").append(' ').append(needBelow ? 1 : 0).append(' ')
                                .append(rock).append(' ').append(hole).append(' ').append(names).append(' ').append(seed).append(' ').append(pos.getX()).append(' ').append(pos.getY()).append(' ')
                                .append(pos.getZ()).append(' ').append(result).append(' ').append(random.draws).append(' ').append(sha(FeaturesCompareKernel263.canonicalDiff(diff))).append('\n');
                    }
                }
                // disk cases
                Block[] diskTargets = {Blocks.STONE, Blocks.DIRT, Blocks.GRAVEL, Blocks.SAND, Blocks.GRASS_BLOCK, Blocks.CLAY, Blocks.WATER, Blocks.AIR, Blocks.DEEPSLATE, Blocks.SANDSTONE};
                Block[] diskStates = {Blocks.CLAY, Blocks.GRAVEL, Blocks.SAND, Blocks.SANDSTONE, Blocks.STONE, Blocks.DIRT, Blocks.MAGMA_BLOCK, Blocks.WATER};
                for (int c = 0; c < 50; c++) {
                    int rmin = below(5);
                    int rmax = rmin + below(5);
                    int half = below(5);
                    int nt = 1 + below(4);
                    Block[] targets = new Block[nt];
                    StringBuilder names = new StringBuilder();
                    for (int i = 0; i < nt; i++) {
                        targets[i] = diskTargets[below(diskTargets.length)];
                        names.append(i == 0 ? "" : ",").append(net.minecraft.core.registries.BuiltInRegistries.BLOCK.getKey(targets[i]));
                    }
                    Block st = diskStates[below(diskStates.length)];
                    Feature feature = new net.minecraft.world.level.levelgen.feature.DiskFeature(
                            net.minecraft.core.Holder.direct(net.minecraft.world.level.levelgen.feature.stateproviders.BlockStateProvider.of(st)),
                            net.minecraft.world.level.levelgen.blockpredicates.BlockPredicate.matchesBlocks(targets),
                            net.minecraft.util.valueproviders.UniformInt.of(rmin, rmax), half);
                    for (int p = 0; p < 12; p++) {
                        FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                        long seed = below(1 << 30);
                        Counting random = new Counting(seed);
                        int px = below(16), pz = below(16);
                        int top = scratch.region.getHeight(Heightmap.Types.OCEAN_FLOOR_WG, cx * 16 + px, cz * 16 + pz);
                        BlockPos pos = new BlockPos(cx * 16 + px, top - 3 + below(7), cz * 16 + pz);
                        String head = frame.getFileName() + " disk " + rmin + " " + rmax + " " + half + " " + names + " " + net.minecraft.core.registries.BuiltInRegistries.BLOCK.getKey(st)
                                + " " + seed + " " + pos.getX() + " " + pos.getY() + " " + pos.getZ();
                        boolean result;
                        try {
                            result = feature.place(scratch.region, generator, random, pos);
                        } catch (RuntimeException e) {
                            text.append(head).append(" EXC\n");
                            continue;
                        }
                        byte[] diff = FeaturesCodec263.encodeDiff(scratch, random.draws, new FeaturesCodec263.DiffStats());
                        text.append(head).append(' ').append(result).append(' ').append(random.draws).append(' ').append(sha(FeaturesCompareKernel263.canonicalDiff(diff))).append('\n');
                    }
                }
                // random region write sequences
                Block[] pool = {Blocks.STONE, Blocks.WATER, Blocks.LAVA, Blocks.OAK_LEAVES, Blocks.BROWN_MUSHROOM, Blocks.RED_MUSHROOM, Blocks.SOUL_SAND, Blocks.MAGMA_BLOCK,
                        Blocks.CHEST, Blocks.TRAPPED_CHEST, Blocks.FURNACE, Blocks.GLASS, Blocks.AIR, Blocks.AIR, Blocks.CAVE_AIR, Blocks.OAK_LOG, Blocks.GRASS_BLOCK, Blocks.SAND,
                        Blocks.DEEPSLATE_IRON_ORE, Blocks.SCULK, Blocks.SNOW_BLOCK, Blocks.ICE, Blocks.KELP_PLANT, Blocks.SEAGRASS, Blocks.MOSS_BLOCK, Blocks.COBWEB, Blocks.GLOWSTONE, Blocks.TNT};
                int[] flagPool = {2, 2, 2, 18, 3, 16, 2, 19};
                for (int seq = 0; seq < 30; seq++) {
                    FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                    int px = below(40) - 12, pz = below(40) - 12;
                    int x = cx * 16 + px, z = cz * 16 + pz;
                    int top;
                    try {
                        top = scratch.region.getHeight(Heightmap.Types.OCEAN_FLOOR_WG, x, z);
                    } catch (RuntimeException e) {
                        continue;
                    }
                    int n = 4 + below(14);
                    StringBuilder ops = new StringBuilder();
                    int written = 0;
                    for (int i = 0; i < n; i++) {
                        BlockState st = pool[below(pool.length)].defaultBlockState();
                        int dy = below(9) - 4;
                        int fl = flagPool[below(flagPool.length)];
                        if (below(10) == 0) {
                            x += below(3) - 1;
                        }
                        scratch.region.setBlock(new BlockPos(x, top + dy, z), st, fl);
                        ops.append(written++ == 0 ? "" : ";").append(stateText(st)).append('@').append(x).append('@').append(top + dy).append('@').append(z).append('@').append(fl);
                    }
                    int ticks = below(3);
                    for (int t = 0; t < ticks; t++) {
                        BlockPos tp = new BlockPos(x + below(3) - 1, top - 4 + below(3), z);
                        boolean lava = below(2) == 0;
                        for (int d = 0; d < 1 + below(2); d++) {
                            scratch.region.scheduleTick(tp, lava ? Fluids.LAVA : Fluids.WATER, 0);
                        }
                        ops.append(";T").append(lava ? "lava" : "water").append('@').append(tp.getX()).append('@').append(tp.getY()).append('@').append(tp.getZ());
                    }
                    byte[] diff = FeaturesCodec263.encodeDiff(scratch, 0, new FeaturesCodec263.DiffStats());
                    text.append(frame.getFileName()).append(" seq ").append(top).append(' ').append(ops).append(' ').append(sha(FeaturesCompareKernel263.canonicalDiff(diff))).append('\n');
                }

                // Plain-air writes into a guaranteed empty high section.  The JVM's ProtoChunk shortcut leaves the
                // section untouched; the trace count/hash make that otherwise invisible behavior observable.
                {
                    FeaturesTrace263 trace = new FeaturesTrace263(true);
                    FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, trace);
                    trace.begin(0, 0, "synthetic-air-empty-section");
                    int ax = cx * 16 + 1;
                    int ay = 300;
                    int az = cz * 16 + 1;
                    scratch.region.setBlock(new BlockPos(ax, ay, az), Blocks.AIR.defaultBlockState(), 2);
                    scratch.region.setBlock(new BlockPos(ax + 1, ay, az), Blocks.AIR.defaultBlockState(), 18);
                    scratch.region.setBlock(new BlockPos(ax + 2, ay, az), Blocks.AIR.defaultBlockState(), 19);
                    byte[] diff = FeaturesCodec263.encodeDiff(scratch, 0, new FeaturesCodec263.DiffStats());
                    String[] summary = traceWriteSummary(trace);
                    text.append(frame.getFileName()).append(" air ").append(ax).append(' ').append(ay).append(' ').append(az).append(' ')
                            .append(summary[0]).append(' ').append(summary[1]).append(' ').append(sha(FeaturesCompareKernel263.canonicalDiff(diff))).append('\n');
                }

                // Two distinct block ticks in one chunk.  This is deliberately separate from fluid ticks so the
                // ordered block-tick encoder and its mutation hook have JVM evidence.
                {
                    FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                    int tx = cx * 16 + 2;
                    int ty = 300;
                    int tz = cz * 16 + 2;
                    scratch.region.scheduleTick(new BlockPos(tx, ty, tz), Blocks.STONE, 0);
                    scratch.region.scheduleTick(new BlockPos(tx + 1, ty, tz), Blocks.DIRT, 0);
                    byte[] diff = FeaturesCodec263.encodeDiff(scratch, 0, new FeaturesCodec263.DiffStats());
                    text.append(frame.getFileName()).append(" blockticks ").append(tx).append(' ').append(ty).append(' ').append(tz).append(' ')
                            .append(net.minecraft.core.registries.BuiltInRegistries.BLOCK.getId(Blocks.STONE))
                            .append(' ').append(net.minecraft.core.registries.BuiltInRegistries.BLOCK.getId(Blocks.DIRT)).append(' ')
                            .append(sha(FeaturesCompareKernel263.canonicalDiff(diff))).append('\n');
                }
            }
            Files.writeString(Path.of(out), text, StandardCharsets.UTF_8);
            System.out.println("FEATURES_SYNTH_AUDIT lines=" + text.chars().filter(ch -> ch == '\n').count() + " out=" + out);
        } catch (IOException | java.security.NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }
}
