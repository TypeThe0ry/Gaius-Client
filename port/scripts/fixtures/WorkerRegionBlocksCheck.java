package org.teavm.runtime.fs.memory;

import java.security.MessageDigest;
import java.util.Arrays;
import java.util.HexFormat;
import java.util.Random;
import org.teavm.runtime.fs.VirtualFileAccessor;

/** Run against both upstream core and the patched WasmGC core on the JVM. */
public final class WorkerRegionBlocksCheck {
    private static final int BLOCK = 65536;

    public static void main(String[] args) throws Exception {
        boolean patched = args[0].equals("patched");
        InMemoryVirtualDirectory directory = new InMemoryVirtualDirectory("region");
        InMemoryVirtualFile temporary = directory.createFile(".gaius-write-1-r.0.0.mca");
        String name = "r.0.0.mca";
        var previous = directory.createFile(name);
        InMemoryVirtualFile other = directory.createFile("level.dat");
        Random random = new Random(24080705L);
        byte[] initial = new byte[11 * BLOCK + 7821];
        for (int i = 0; i < initial.length; i++) {
            initial[i] = (byte) ((i >>> 2) % 21);
        }
        byte[] randomBlock = new byte[BLOCK];
        random.nextBytes(randomBlock);
        System.arraycopy(randomBlock, 0, initial, 2 * BLOCK, BLOCK);
        var restoration = temporary.createAccessor(false, true, false);
        try (AutoCloseable ignored = restoration::close) {
            restoration.resize(0);
            restoration.write(initial, 0, initial.length);
            restoration.flush();
        }
        require(directory.adopt(temporary, name), "restore adoption");
        require(directory.getChildFile(name) != previous, "previous VFS entry replacement");
        require(new InMemoryVirtualFile(name).createAccessor(true, false, false) == null,
                "detached file guard");
        InMemoryVirtualFile region = (InMemoryVirtualFile) directory.getChildFile(name);
        require(region == temporary, "adoption retained VFS file identity");
        require(Arrays.equals(initial, readAll(region)), "restore bytes");
        if (patched) {
            require(region.data.length == 0, "created a dense data array for a region");
        }
        final MessageDigest trace = MessageDigest.getInstance("SHA-256");
        var updateWriter = region.createAccessor(true, true, true);
        var reader = region.createAccessor(true, false, false);
        try (AutoCloseable closeWriter = updateWriter::close; AutoCloseable closeReader = reader::close) {
            require(updateWriter.tell() == initial.length, "append position");
            updateWriter.seek(20 * BLOCK + 9);
            updateWriter.write(randomBlock, 100, 400);
            updateWriter.resize(14 * BLOCK + 5);
            updateWriter.resize(21 * BLOCK);
            for (int step = 0; step < 1000; step++) {
                apply(random, trace, updateWriter, reader);
                require(updateWriter.size() == reader.size() && updateWriter.size() == region.length(), "size sharing");
            }
        }
        var truncateWriter = region.createAccessor(false, true, false);
        try (AutoCloseable ignored = truncateWriter::close) {
            require(region.length() == 0, "writable non-append truncation");
            truncateWriter.resize(4 * BLOCK + 1);
        }
        trace.update(readAll(region));
        region.setReadOnly(true);
        require(region.createAccessor(true, true, true) == null, "read-only guard");
        require(region.createAccessor(true, false, false) != null, "read-only file read access");
        var otherWriter = other.createAccessor(false, true, false);
        try (AutoCloseable ignored = otherWriter::close) {
            otherWriter.write(initial, 0, 100);
        }
        require(other.data.length >= 100, "non-region file lost dense path");
        System.out.println("WORKER_REGION_BLOCKS_TRACE " + HexFormat.of().formatHex(trace.digest()));
    }

    private static void apply(Random random, MessageDigest trace, VirtualFileAccessor writer,
            VirtualFileAccessor reader) throws Exception {
        int pos = random.nextInt(21 * BLOCK);
        switch (random.nextInt(5)) {
            case 0 -> writer.resize(pos);
            case 1, 2 -> {
                byte[] bytes = new byte[random.nextInt(2 * BLOCK)];
                random.nextBytes(bytes);
                writer.seek(pos);
                writer.write(bytes, 0, bytes.length);
            }
            default -> {
                byte[] bytes = new byte[random.nextInt(2 * BLOCK) + 1];
                reader.seek(pos / 2);
                reader.skip(pos - reader.tell());
                int read = reader.read(bytes, 1, bytes.length - 1);
                require(reader.tell() == pos + read, "read cursor");
                trace.update(bytes, 1, read);
            }
        }
    }

    private static byte[] readAll(InMemoryVirtualFile region) throws Exception {
        var accessor = region.createAccessor(true, false, false);
        try (AutoCloseable ignored = accessor::close) {
            byte[] bytes = new byte[accessor.size()];
            require(accessor.read(bytes, 0, bytes.length) == bytes.length, "complete read");
            require(accessor.read(bytes, 0, 1) == 0, "accessor EOF convention");
            return bytes;
        }
    }

    private static void require(boolean ok, String message) {
        if (!ok) {
            throw new AssertionError(message);
        }
    }
}
