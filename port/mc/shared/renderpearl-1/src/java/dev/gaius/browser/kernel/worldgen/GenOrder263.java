package dev.gaius.browser.kernel.worldgen;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.HashSet;
import java.util.HexFormat;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.minecraft.core.Holder;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.Tag;
import net.minecraft.server.level.ServerChunkCache;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.chunk.storage.SerializableChunkData;
import net.minecraft.world.level.levelgen.Heightmap;

/**
 * Same-order generation experiment (default off): runs an explicit list of chunk requests on the
 * server thread, one blocking {@code getChunk} at a time, and dumps every requested FULL chunk with
 * semantic fields normalized separately from the raw NBT record, which preserves HashMap iteration order.
 * The one class is compiled into the JVM parity harness (vanilla jar) and into the Wasm server
 * (VersionOps.genOrderStart), so both sides execute the identical request loop and dump code.
 *
 * <p>Ops text: {@code F x z} requests FEATURES, {@code I x z} requests INITIALIZE_LIGHT, and {@code U x z} requests FULL and dumps it;
 * ops are separated by newlines or semicolons and run strictly in the given order.
 *
 * <p>Dump record of one chunk (lines): {@code CHUNK x z status}, {@code VOX} (run-length encoded global
 * block-state ids in section, y, z, x order, {@code id*run} separated by commas), {@code BN} (biome names)
 * and {@code BIO} (run-length encoded indexes into BN, section, y, z, x order of quart cells), {@code HM}
 * (heightmap raw data), {@code K} (hash of every top-level NBT key of the saved chunk),
 * {@code KEYS} (key order of the structure maps), {@code S} (hash of the block states, biomes and light of every saved section), {@code TXT} (canonical text of the
 * small order-sensitive keys), {@code RAW} (SHA-256 and length of the serialized chunk NBT bytes without the light
 * arrays: map iteration order included), {@code CAN} (hash of the canonical text of the same tag), {@code LIGHT}.
 * When {@code gaius.genorder.rawDumpDir} is set, {@code RAW_BYTES} also carries the exact bytes for the JVM harness.
 */
public final class GenOrder263 {
    private GenOrder263() {
    }

    /** Receives the dump record of each U op and log lines. */
    public interface Sink {
        void chunk(int op, String record);

        void log(String line);
    }

    /** 128-bit hash (two independent 64-bit mixers), identical on every runtime. */
    static final class H {
        long a = 0xcbf29ce484222325L;
        long b = 0x84222325cbf29ce4L;

        void u8(int v) {
            int x = v & 0xff;
            a = (a ^ x) * 0x100000001b3L;
            b = (b + x + 0x9e3779b97f4a7c15L) * 0xbf58476d1ce4e5b9L;
            b ^= b >>> 29;
        }

        void text(String s) {
            for (int i = 0; i < s.length(); i++) {
                char c = s.charAt(i);
                u8(c);
                u8(c >>> 8);
            }
        }

        void bytes(byte[] data, int length) {
            for (int i = 0; i < length; i++) {
                u8(data[i]);
            }
        }

        String hex() {
            return hex64(a) + hex64(b);
        }

        static String hex64(long v) {
            String s = Long.toHexString(v);
            StringBuilder out = new StringBuilder(16);
            for (int i = s.length(); i < 16; i++) {
                out.append('0');
            }
            return out.append(s).toString();
        }
    }

    private static String hashOf(String text) {
        H h = new H();
        h.text(text);
        return h.hex();
    }

    /** Ids of every block state seen by a dump, for the id to name table. */
    private static final Set<Integer> USED = new HashSet<>();

    public static String stateTable() {
        Integer[] ids = USED.toArray(new Integer[0]);
        Arrays.sort(ids);
        StringBuilder out = new StringBuilder();
        for (Integer id : ids) {
            out.append(id).append('\t').append(Block.stateById(id.intValue())).append('\n');
        }
        return out.toString();
    }

    public static void resetState() {
        USED.clear();
    }

    /** Runs the ops; returns a one-line summary. Blocking: call on the server thread only. */
    public static String run(ServerLevel level, String ops, Sink sink) {
        ServerChunkCache chunks = level.getChunkSource();
        List<int[]> list = parse(ops);
        Set<Long> requested = new HashSet<>();
        int minX = Integer.MAX_VALUE;
        int minZ = Integer.MAX_VALUE;
        int maxX = Integer.MIN_VALUE;
        int maxZ = Integer.MIN_VALUE;
        long startedAt = System.nanoTime();
        int dumped = 0;
        for (int i = 0; i < list.size(); i++) {
            int[] op = list.get(i);
            int x = op[1];
            int z = op[2];
            minX = Math.min(minX, x);
            maxX = Math.max(maxX, x);
            minZ = Math.min(minZ, z);
            maxZ = Math.max(maxZ, z);
            if (op[0] != 'U') {
                requested.add(key(x, z));
                ChunkAccess chunk = chunks.getChunk(x, z, op[0] == 'I' ? ChunkStatus.INITIALIZE_LIGHT : ChunkStatus.FEATURES, true);
                if (chunk == null) {
                    throw new IllegalStateException("chunk " + x + "," + z + " was not generated");
                }
            } else {
                ChunkAccess chunk = chunks.getChunk(x, z, ChunkStatus.FULL, true);
                if (chunk == null) {
                    throw new IllegalStateException("chunk " + x + "," + z + " was not generated");
                }
                sink.chunk(i, dump(level, chunk));
                dumped++;
            }
            if ((i & 31) == 31) {
                sink.log("op " + (i + 1) + "/" + list.size() + " ms=" + ((System.nanoTime() - startedAt) / 1000000L));
            }
        }
        // Interference check: a chunk at FEATURES or later that no F op asked for was decorated by
        // something else (a ticket, a neighbour request), so the realized order is not the requested one.
        int unrequested = 0;
        StringBuilder which = new StringBuilder();
        if (!list.isEmpty()) {
            for (int z = minZ - 3; z <= maxZ + 3; z++) {
                for (int x = minX - 3; x <= maxX + 3; x++) {
                    if (requested.contains(key(x, z))) {
                        continue;
                    }
                    ChunkAccess chunk = chunks.getChunk(x, z, ChunkStatus.FEATURES, false);
                    if (chunk != null) {
                        unrequested++;
                        if (which.length() < 400) {
                            which.append(x).append(',').append(z).append(' ');
                        }
                    }
                }
            }
        }
        return "ops=" + list.size() + " dumped=" + dumped + " unrequestedFeatures=" + unrequested
                + (unrequested > 0 ? " [" + which + "]" : "")
                + " ms=" + ((System.nanoTime() - startedAt) / 1000000L);
    }

    private static long key(int x, int z) {
        return ((long) x << 32) ^ (z & 0xffffffffL);
    }

    private static List<int[]> parse(String text) {
        List<int[]> out = new ArrayList<>();
        int start = 0;
        int n = text.length();
        while (start <= n) {
            int end = start;
            while (end < n && text.charAt(end) != '\n' && text.charAt(end) != ';') {
                end++;
            }
            String line = text.substring(start, end).trim();
            if (!line.isEmpty()) {
                char kind = line.charAt(0);
                if (kind != 'F' && kind != 'I' && kind != 'U') {
                    throw new IllegalArgumentException("bad op: " + line);
                }
                String rest = line.substring(1).trim();
                int space = rest.indexOf(' ');
                if (space < 0) {
                    space = rest.indexOf(',');
                }
                if (space < 0) {
                    throw new IllegalArgumentException("bad op: " + line);
                }
                int x = Integer.parseInt(rest.substring(0, space).trim());
                int z = Integer.parseInt(rest.substring(space + 1).trim());
                out.add(new int[] {kind, x, z});
            }
            start = end + 1;
        }
        return out;
    }

    /** The dump record of one chunk. */
    public static String dump(ServerLevel level, ChunkAccess chunk) {
        // The same priming the seed-parity harness does before it serializes a chunk.
        Heightmap.primeHeightmaps(chunk, new HashSet<>(Arrays.asList(
                Heightmap.Types.WORLD_SURFACE_WG, Heightmap.Types.OCEAN_FLOOR_WG)));
        StringBuilder out = new StringBuilder(1 << 16);
        out.append("CHUNK ").append(chunk.getPos().x()).append(' ').append(chunk.getPos().z()).append(' ')
                .append(chunk.getPersistedStatus().getName()).append('\n');
        LevelChunkSection[] sections = chunk.getSections();
        out.append("SECTIONS ").append(sections.length).append('\n');
        // voxels
        out.append("VOX ");
        int runId = -1;
        int runLen = 0;
        boolean first = true;
        for (LevelChunkSection section : sections) {
            for (int y = 0; y < 16; y++) {
                for (int z = 0; z < 16; z++) {
                    for (int x = 0; x < 16; x++) {
                        BlockState state = section.getBlockState(x, y, z);
                        int id = Block.getId(state);
                        if (id == runId) {
                            runLen++;
                        } else {
                            if (runLen > 0) {
                                first = emit(out, first, runId, runLen);
                            }
                            runId = id;
                            runLen = 1;
                            USED.add(id);
                        }
                    }
                }
            }
        }
        if (runLen > 0) {
            emit(out, first, runId, runLen);
        }
        out.append('\n');
        // biomes
        List<String> names = new ArrayList<>();
        StringBuilder bio = new StringBuilder();
        int bRun = -1;
        int bLen = 0;
        boolean bFirst = true;
        for (LevelChunkSection section : sections) {
            for (int y = 0; y < 4; y++) {
                for (int z = 0; z < 4; z++) {
                    for (int x = 0; x < 4; x++) {
                        Holder<Biome> holder = section.getNoiseBiome(x, y, z);
                        String name = holder.getRegisteredName();
                        int index = names.indexOf(name);
                        if (index < 0) {
                            index = names.size();
                            names.add(name);
                        }
                        if (index == bRun) {
                            bLen++;
                        } else {
                            if (bLen > 0) {
                                bFirst = emit(bio, bFirst, bRun, bLen);
                            }
                            bRun = index;
                            bLen = 1;
                        }
                    }
                }
            }
        }
        if (bLen > 0) {
            emit(bio, bFirst, bRun, bLen);
        }
        out.append("BN ");
        for (int i = 0; i < names.size(); i++) {
            out.append(i == 0 ? "" : "|").append(names.get(i));
        }
        out.append('\n').append("BIO ").append(bio).append('\n');
        // heightmaps
        Collection<Map.Entry<Heightmap.Types, Heightmap>> maps = chunk.getHeightmaps();
        List<String> mapNames = new ArrayList<>();
        for (Map.Entry<Heightmap.Types, Heightmap> entry : maps) {
            mapNames.add(entry.getKey().name());
        }
        String[] sortedNames = mapNames.toArray(new String[0]);
        Arrays.sort(sortedNames);
        for (String name : sortedNames) {
            for (Map.Entry<Heightmap.Types, Heightmap> entry : maps) {
                if (entry.getKey().name().equals(name)) {
                    long[] data = entry.getValue().getRawData();
                    H h = new H();
                    for (long v : data) {
                        h.text(Long.toString(v));
                        h.u8(',');
                    }
                    out.append("HM ").append(name).append(' ').append(h.hex()).append(' ');
                    StringBuilder values = new StringBuilder();
                    for (int z = 0; z < 16; z++) {
                        for (int x = 0; x < 16; x++) {
                            values.append(entry.getValue().getFirstAvailable(x, z)).append(',');
                        }
                    }
                    out.append(values).append('\n');
                }
            }
        }
        // the saved NBT
        CompoundTag tag = SerializableChunkData.copyOf(level, chunk).write();
        String[] keys = tag.keySet().toArray(new String[0]);
        Arrays.sort(keys);
        for (String key : keys) {
            String text = tag.get(key).toString();
            out.append("K ").append(key).append(' ').append(text.length()).append(' ').append(hashOf(text)).append('\n');
            if (key.equals("block_entities") || key.equals("block_ticks") || key.equals("fluid_ticks")
                    || key.equals("PostProcessing")) {
                out.append("TXT ").append(key).append(' ').append(text).append('\n');
            }
        }
        // Key iteration order of the structure maps as the compound stores it (the HashMap order of that runtime):
        // the saved bytes depend on it when two keys share a bucket.
        CompoundTag structures = tag.getCompoundOrEmpty("structures");
        for (String sub : new String[] {"starts", "References"}) {
            StringBuilder order = new StringBuilder();
            for (String name : structures.getCompoundOrEmpty(sub).keySet()) {
                order.append(order.length() == 0 ? "" : ",").append(name);
            }
            out.append("KEYS ").append(sub).append(' ').append(order).append('\n');
        }
        ListTag sectionTags = tag.getListOrEmpty("sections");
        H lightAll = new H();
        for (int i = 0; i < sectionTags.size(); i++) {
            CompoundTag section = sectionTags.getCompoundOrEmpty(i);
            int sy = section.getByteOr("Y", (byte) 0);
            String states = String.valueOf(section.get("block_states"));
            String biomes = String.valueOf(section.get("biomes"));
            String blockLight = String.valueOf(section.get("BlockLight"));
            String skyLight = String.valueOf(section.get("SkyLight"));
            out.append("S ").append(sy).append(" states ").append(hashOf(states)).append(" biomes ").append(hashOf(biomes))
                    .append(" light ").append(hashOf(blockLight + "|" + skyLight)).append('\n');
            lightAll.text(blockLight);
            lightAll.text(skyLight);
            section.remove("BlockLight");
            section.remove("SkyLight");
        }
        out.append("LIGHT ").append(lightAll.hex()).append('\n');
        String canonical = tag.toString();
        out.append("CAN ").append(canonical.length()).append(' ').append(hashOf(canonical)).append('\n');
        try {
            ByteArrayOutputStream bytes = new ByteArrayOutputStream(1 << 16);
            NbtIo.write(tag, new DataOutputStream(bytes));
            byte[] data = bytes.toByteArray();
            out.append("RAW ").append(data.length).append(' ').append(sha256(data)).append('\n');
            if (System.getProperty("gaius.genorder.rawDumpDir") != null) {
                out.append("RAW_BYTES ").append(base64(data)).append('\n');
            }
        } catch (IOException exception) {
            out.append("RAW error ").append(exception).append('\n');
        }
        out.append("END\n");
        return out.toString();
    }

    private static String sha256(byte[] data) throws IOException {
        try {
            byte[] digest = MessageDigest.getInstance("SHA-256").digest(data);
            StringBuilder text = new StringBuilder(digest.length * 2);
            for (byte value : digest) {
                text.append(String.format("%02x", value & 0xff));
            }
            return text.toString();
        } catch (NoSuchAlgorithmException impossible) {
            throw new IOException("SHA-256 is unavailable", impossible);
        }
    }

    private static String base64(byte[] data) {
        final char[] alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".toCharArray();
        StringBuilder out = new StringBuilder((data.length + 2) / 3 * 4);
        for (int index = 0; index < data.length; index += 3) {
            int remaining = data.length - index;
            int value = (data[index] & 0xff) << 16;
            if (remaining > 1) value |= (data[index + 1] & 0xff) << 8;
            if (remaining > 2) value |= data[index + 2] & 0xff;
            out.append(alphabet[(value >>> 18) & 0x3f]);
            out.append(alphabet[(value >>> 12) & 0x3f]);
            out.append(remaining > 1 ? alphabet[(value >>> 6) & 0x3f] : '=');
            out.append(remaining > 2 ? alphabet[value & 0x3f] : '=');
        }
        return out.toString();
    }

    private static boolean emit(StringBuilder out, boolean first, int id, int run) {
        if (!first) {
            out.append(',');
        }
        out.append(id).append('*').append(run);
        return false;
    }
}
