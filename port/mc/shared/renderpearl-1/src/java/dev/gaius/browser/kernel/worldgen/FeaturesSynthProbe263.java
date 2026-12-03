package dev.gaius.browser.kernel.worldgen;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.chunk.ChunkGenerator;

/**
 * Light probe of the WP6 write stage (JVM diagnostics only, {@code FEATURES_MODE=synth} with
 * {@code -Dgaius.features.synth.light=<out>}): what the real level's light engine answers through the scratch region of
 * a saved FEATURES snapshot, which is what {@code MushroomBlock.canSurvive} ({@code getRawBrightness(pos, 0) < 13}) reads.
 * Per frame and column one line: the run-length encoded answers over every y of the build height for
 * {@code getRawBrightness(pos, 0)}, the real block light, the real sky light and {@code getMaxLocalRawBrightness(pos)}.
 */
public final class FeaturesSynthProbe263 {
    private FeaturesSynthProbe263() {
    }

    private static String rle(int[] values) {
        StringBuilder out = new StringBuilder();
        int i = 0;
        while (i < values.length) {
            int j = i;
            while (j < values.length && values[j] == values[i]) {
                j++;
            }
            out.append(values[i]).append('x').append(j - i);
            if (j < values.length) {
                out.append(',');
            }
            i = j;
        }
        return out.toString();
    }

    public static void lightProbe(ServerLevel level, ChunkGenerator generator) {
        String dir = System.getProperty("gaius.features.synth.frames");
        String out = System.getProperty("gaius.features.synth.light");
        try {
            List<Path> frames = new ArrayList<>();
            try (var stream = Files.list(Path.of(dir))) {
                stream.filter(p -> p.getFileName().toString().endsWith(".fsn1")).sorted().forEach(frames::add);
            }
            StringBuilder text = new StringBuilder();
            int[][] columns = {{0, 0}, {5, 7}, {15, 15}, {8, 2}, {1, 13}, {-16, -16}, {-3, 20}, {31, 31}, {17, 4}};
            int minY = level.getMinY();
            int maxY = level.getMaxY();
            for (Path frame : frames) {
                byte[] bytes = Files.readAllBytes(frame);
                int cx = (bytes[5] & 0xff) | (bytes[6] & 0xff) << 8 | (bytes[7] & 0xff) << 16 | (bytes[8] & 0xff) << 24;
                int cz = (bytes[9] & 0xff) | (bytes[10] & 0xff) << 8 | (bytes[11] & 0xff) << 16 | (bytes[12] & 0xff) << 24;
                FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, bytes, null);
                for (int[] column : columns) {
                    int x = cx * 16 + column[0];
                    int z = cz * 16 + column[1];
                    int n = maxY - minY;
                    int[] raw = new int[n];
                    int[] block = new int[n];
                    int[] sky = new int[n];
                    int[] local = new int[n];
                    for (int y = minY; y < maxY; y++) {
                        BlockPos pos = new BlockPos(x, y, z);
                        raw[y - minY] = scratch.region.getRawBrightness(pos, 0);
                        block[y - minY] = level.getLightEngine().getLayerListener(LightLayer.BLOCK).getLightValue(pos);
                        sky[y - minY] = level.getLightEngine().getLayerListener(LightLayer.SKY).getLightValue(pos);
                        local[y - minY] = scratch.region.getMaxLocalRawBrightness(pos);
                    }
                    int top = scratch.region.getHeight(net.minecraft.world.level.levelgen.Heightmap.Types.WORLD_SURFACE_WG, x, z);
                    text.append(frame.getFileName()).append(' ').append(column[0]).append(' ').append(column[1])
                            .append(" top=").append(top).append(" raw=").append(rle(raw)).append(" block=").append(rle(block))
                            .append(" sky=").append(rle(sky)).append(" local=").append(rle(local)).append('\n');
                }
            }
            Files.writeString(Path.of(out), text);
            System.out.println("FEATURES_SYNTH_LIGHT lines=" + text.chars().filter(ch -> ch == '\n').count() + " out=" + out);
        } catch (IOException e) {
            throw new IllegalStateException(e);
        }
    }
}
