package dev.gaius.browser.kernel.worldgen;

import dev.gaius.browser.kernel.worldgen.FeaturesBuf263.R;
import dev.gaius.browser.kernel.worldgen.FeaturesBuf263.W;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.StructureManager;
import net.minecraft.world.level.WorldGenLevel;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.levelgen.structure.BoundingBox;
import net.minecraft.world.level.levelgen.structure.Structure;
import net.minecraft.world.level.levelgen.structure.StructurePiece;
import net.minecraft.world.level.levelgen.structure.StructureStart;
import net.minecraft.world.level.levelgen.structure.structures.JigsawStructure;

/** Moves the handoff past the last ordered step that needs the vanilla template engine. */
record FeaturesStructurePhase263(int suffixFrom, byte[] frame, String decline) {
    private static final int CITY_STEP = 7;
    private static final int AFTER_CITY = CITY_STEP + 1;
    private static final int REFERENCE_RADIUS = 8;
    private static final int REFERENCE_DIAMETER = 2 * REFERENCE_RADIUS + 1;
    private static final int MAX_STARTS = REFERENCE_DIAMETER * REFERENCE_DIAMETER;
    private static final int MAX_PIECES = 16_384;
    private static final int BINDING_MAGIC = 0x31425253; // SRB1
    private static final int MIN_Y = -64;
    private static final int MAX_Y = 319;
    private static final Identifier CITY = Identifier.withDefaultNamespace("ancient_city");
    private static final byte[] CITY_ID = CITY.toString().getBytes(StandardCharsets.US_ASCII);
    private static final FeaturesStructurePhase263 EMPTY = new FeaturesStructurePhase263(FeaturesDecorate263.SUFFIX_FROM, null, null);

    static FeaturesStructurePhase263 plan(WorldGenLevel region, StructureManager manager, ChunkAccess chunk) {
        if (!manager.shouldGenerateStructures()) return EMPTY;
        var registry = region.registryAccess().lookupOrThrow(Registries.STRUCTURE);
        ChunkPos center = chunk.getPos();
        BoundingBox area = FeaturesDecorate263.writableArea(chunk);
        List<StructureStart> city = null;
        Structure cityStructure = null;
        for (Structure structure : registry) {
            int step = structure.step().ordinal();
            if (step < FeaturesDecorate263.SUFFIX_FROM) continue;
            var starts = manager.startsForStructure(center.x(), center.z(), structure);
            if (starts.isEmpty()) continue;
            if (structure instanceof JigsawStructure) {
                if (starts.stream().noneMatch(start -> FeaturesDecorate263.intersects(start, area))) continue;
                if (step == CITY_STEP && CITY.equals(registry.getKey(structure))
                        && region.getMinY() == MIN_Y && region.getMaxY() == MAX_Y
                        && area.minY() == MIN_Y + 1 && area.maxY() == MAX_Y
                        && vanillaDecoration(region)) {
                    city = starts;
                    cityStructure = structure;
                    continue;
                }
            }
            var id = registry.getKey(structure);
            return new FeaturesStructurePhase263(FeaturesDecorate263.SUFFIX_FROM, null,
                    id == null ? "STRUCTURE_STATE_UNAVAILABLE" : FeaturesDecorate263.UNSUPPORTED_STRUCTURE + id);
        }
        if (city == null) return EMPTY;
        byte[] frame = encode(region, manager, chunk, cityStructure, area, city);
        return frame == null
                ? new FeaturesStructurePhase263(FeaturesDecorate263.SUFFIX_FROM, null, FeaturesDecorate263.UNSUPPORTED_STRUCTURE + CITY)
                : new FeaturesStructurePhase263(AFTER_CITY, frame, null);
    }

    private static boolean vanillaDecoration(WorldGenLevel region) {
        // WorldgenRandom's pending Gaussian can survive per-feature reseeding. Only the audited vanilla
        // suffix is known never to consume it after step 7; an altered feature graph stays on the full Java path.
        var config = region.getLevel().getServer().getWorldData().getDataConfiguration();
        return config.dataPacks().getEnabled().equals(List.of("vanilla"))
                && config.enabledFeatures().equals(FeatureFlags.VANILLA_SET);
    }

    private static byte[] encode(WorldGenLevel region, StructureManager manager, ChunkAccess chunk,
            Structure structure, BoundingBox area, List<StructureStart> starts) {
        ChunkPos center = chunk.getPos();
        var actualReferences = chunk.getReferencesForStructure(structure);
        if (starts.isEmpty() || starts.size() > MAX_STARTS || starts.size() != actualReferences.size()) return null;
        var claims = new HashMap<ChunkPos, StructureStart>();
        W writer = new W(128);
        writeBox(writer, area);
        writer.u8(AFTER_CITY);
        writer.vi(starts.size());
        for (StructureStart start : starts) {
            ChunkPos owner = start.getChunkPos();
            if (!local(center.x(), center.z(), owner.x(), owner.z()) || claims.put(owner, start) != null
                    || !writeStart(writer, owner, structure, start)) return null;
        }
        // Walk the center's actual reference set, not the decoration list. Take the owner position and
        // the corresponding start from the referenced chunk itself; never construct these records from claims.
        writer.i32(BINDING_MAGIC);
        writer.vi(actualReferences.size());
        for (var it = actualReferences.iterator(); it.hasNext();) {
            ChunkPos owner = ChunkPos.unpack(it.nextLong());
            if (!local(center.x(), center.z(), owner.x(), owner.z())) return null;
            var ownerChunk = region.getChunk(owner.x(), owner.z(), ChunkStatus.STRUCTURE_STARTS);
            if (ownerChunk == null || !owner.equals(ownerChunk.getPos())) return null;
            var actual = manager.getStartForStructure(structure, ownerChunk);
            if (actual == null || claims.get(owner) != actual || !owner.equals(actual.getChunkPos())
                    || !writeStart(writer, ownerChunk.getPos(), structure, actual)) return null;
        }
        return writer.toArray();
    }

    private static boolean writeStart(W writer, ChunkPos owner, Structure structure, StructureStart start) {
        List<StructurePiece> pieces = start.getPieces();
        if (!start.isValid() || start.getStructure() != structure || pieces.isEmpty() || pieces.size() > MAX_PIECES) return false;
        writer.i32(owner.x());
        writer.i32(owner.z());
        writer.bytes(CITY_ID, 0, CITY_ID.length);
        BoundingBox startBox = start.getBoundingBox();
        writeBox(writer, startBox);
        writer.vi(pieces.size());
        for (var piece : pieces) {
            BoundingBox pieceBox = piece.getBoundingBox();
            if (!contains(startBox, pieceBox)) return false;
            writeBox(writer, pieceBox);
        }
        return true;
    }

    static int decode(R reader, int cx, int cz, int minY, int maxY) {
        if (minY != MIN_Y || maxY != MAX_Y) throw new IllegalStateException("FSN1 structure phase domain");
        int x = Math.multiplyExact(cx, 16);
        int z = Math.multiplyExact(cz, 16);
        BoundingBox area = readBox(reader);
        if (area.minX() != x || area.maxX() != Math.addExact(x, 15)
                || area.minZ() != z || area.maxZ() != Math.addExact(z, 15)
                || area.minY() != Math.addExact(minY, 1) || area.maxY() != maxY
                || reader.u8() != AFTER_CITY) throw new IllegalStateException("FSN1 structure phase area or cutoff");
        int[] offsets = new int[MAX_STARTS];
        int[] lengths = new int[MAX_STARTS];
        boolean intersects = false;
        int n = count(reader, MAX_STARTS);
        for (int i = 0; i < n; i++) {
            int offset = reader.pos();
            int index = referenceIndex(reader, cx, cz);
            if (lengths[index] != 0) throw new IllegalStateException("FSN1 duplicate structure claim");
            if (!Arrays.equals(reader.bytes(CITY_ID.length), CITY_ID)) throw new IllegalStateException("FSN1 structure id");
            BoundingBox start = readBox(reader);
            int pieces = count(reader, MAX_PIECES);
            for (int p = 0; p < pieces; p++) {
                BoundingBox piece = readBox(reader);
                if (!contains(start, piece)) throw new IllegalStateException("FSN1 piece outside structure start");
                intersects |= piece.intersects(area);
            }
            offsets[index] = offset;
            lengths[index] = reader.pos() - offset;
        }
        if (!intersects) throw new IllegalStateException("FSN1 inactive structure phase");
        if (reader.i32() != BINDING_MAGIC || reader.vi() != n) {
            throw new IllegalStateException("FSN1 structure binding header or count");
        }
        for (int i = 0; i < n; i++) {
            int offset = reader.pos();
            int index = referenceIndex(reader, cx, cz);
            int length = lengths[index];
            reader.seek(offset);
            if (length == 0 || !reader.consumeEqual(offsets[index], length)) {
                throw new IllegalStateException("FSN1 structure binding differs from claim");
            }
            lengths[index] = 0;
        }
        return AFTER_CITY;
    }

    private static int referenceIndex(R reader, int cx, int cz) {
        int x = reader.i32();
        int z = reader.i32();
        if (!local(cx, cz, x, z)) throw new IllegalStateException("FSN1 structure reference coordinate");
        return (z - cz + REFERENCE_RADIUS) * REFERENCE_DIAMETER + (x - cx + REFERENCE_RADIUS);
    }

    private static boolean local(int cx, int cz, int x, int z) {
        return Math.abs((long) cx - x) <= REFERENCE_RADIUS && Math.abs((long) cz - z) <= REFERENCE_RADIUS;
    }

    private static int count(R reader, int maximum) {
        int count = reader.vi();
        if (count < 1 || count > maximum) throw new IllegalStateException("FSN1 structure count");
        return count;
    }

    private static boolean contains(BoundingBox outer, BoundingBox inner) {
        return outer.minX() <= inner.minX() && outer.maxX() >= inner.maxX()
                && outer.minY() <= inner.minY() && outer.maxY() >= inner.maxY()
                && outer.minZ() <= inner.minZ() && outer.maxZ() >= inner.maxZ();
    }

    private static void writeBox(W writer, BoundingBox box) {
        writer.i32(box.minX());
        writer.i32(box.minY());
        writer.i32(box.minZ());
        writer.i32(box.maxX());
        writer.i32(box.maxY());
        writer.i32(box.maxZ());
    }

    private static BoundingBox readBox(R reader) {
        int minX = reader.i32();
        int minY = reader.i32();
        int minZ = reader.i32();
        int maxX = reader.i32();
        int maxY = reader.i32();
        int maxZ = reader.i32();
        if (minX > maxX || minY > maxY || minZ > maxZ) throw new IllegalStateException("FSN1 invalid structure bounds");
        if (!packable(minX, minY, minZ) || !packable(maxX, maxY, maxZ)) {
            throw new IllegalStateException("FSN1 invalid structure coordinate");
        }
        return new BoundingBox(minX, minY, minZ, maxX, maxY, maxZ);
    }

    private static boolean packable(int x, int y, int z) {
        var pos = new BlockPos(x, y, z);
        return BlockPos.of(pos.asLong()).equals(pos);
    }
}
