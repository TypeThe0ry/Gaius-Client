package dev.gaius.tools;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.HexFormat;
import java.util.TreeMap;
import org.objectweb.asm.ClassReader;

/** Byte-level lock for the eight classes regenerated from the local game input. */
final class LocalBridgeLock {
    private LocalBridgeLock() {}

    static void verify(String version, byte[]... classes) throws IOException {
        String expected = switch (version) {
            case "26.3" -> "51afd7a3b64cb6bc0a1f7f09ce0f8238bbfcbfb92b4d2e717642ff9770742c1c";
            case "26.2" -> "70a37de02e3ef06af5a2875c4f37c8ec2a11b6faf7ba137269274c66735960d0";
            case "1.21.11" -> "8d66dc2e09a5769dd592b4aa56b9de3b31f223567fab62b3de1bbe239fd6b552";
            default -> throw new IOException("No local bridge class digest for " + version);
        };
        var entries = new TreeMap<String, String>();
        for (var bytes : classes) {
            String path = new ClassReader(bytes).getClassName() + ".class";
            if (entries.putIfAbsent(path, sha256(bytes)) != null) {
                throw new IOException("Duplicate local bridge: " + path);
            }
        }
        // Hash the sorted sha256sum-format entries, independent of the ZIP layout and build path.
        var manifest = new StringBuilder();
        entries.forEach((path, digest) -> manifest.append(digest).append("  ").append(path).append('\n'));
        String actual = sha256(manifest.toString().getBytes(StandardCharsets.UTF_8));
        if (!expected.equals(actual)) {
            throw new IOException("Local bridge SHA-256 mismatch for " + version + ": expected " + expected
                    + ", got " + actual + "; check the locally prepared client and build profile");
        }
        System.out.println("Local bridge SHA-256 (" + version + "): " + actual);
    }

    private static String sha256(byte[] bytes) {
        try {
            return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(bytes));
        } catch (NoSuchAlgorithmException impossible) {
            throw new AssertionError(impossible);
        }
    }
}
