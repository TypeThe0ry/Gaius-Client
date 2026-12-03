package dev.gaius.tools;

import dev.gaius.tools.bridges.*;
import org.objectweb.asm.ClassReader;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.jar.JarFile;

/** Emits the Gaius-owned same-package bridges before compiling their Java callers. */
public final class BrowserBridges {
    private BrowserBridges() {}

    public static void main(String[] args) throws IOException {
        if (args.length < 4) {
            throw new IllegalArgumentException("Usage: BrowserBridges <patchSet> <renderSeam> <src|client> "
                    + "<classes-dir> [<version> <local-client-jar> (required for src)]");
        }
        boolean legacy = switch (args[0]) {
            case "legacy-12111" -> true;
            case "modern" -> false;
            default -> throw new IllegalArgumentException("Unknown bridge patch set: " + args[0]);
        };
        boolean renderpearl = args[1].startsWith("renderpearl-");
        Path output = Path.of(args[3]);
        switch (args[2]) {
            case "client" -> {
                if (args.length != 4) {
                    throw new IllegalArgumentException("Client bridges take no extra arguments");
                }
                if (legacy) {
                    emit(output, BrowserModelDependencySchedulerLegacyAsm.emit(),
                            BrowserModelDependencySchedulerNestedDiscoveryTaskLegacyAsm.emit());
                } else {
                    emit(output, BrowserModelDependencySchedulerAsm.emit(),
                            BrowserModelDependencySchedulerNestedDiscoveryTaskAsm.emit());
                    if (!renderpearl) {
                        emit(output, BrowserNoiseGraphMapperAsm.emit());
                    }
                }
            }
            case "src" -> {
                if (args.length != 6) {
                    throw new IllegalArgumentException("Source bridges require <version> and <local-client-jar>");
                }
                try (var jar = new JarFile(Path.of(args[5]).toFile())) {
                    byte[][] local = {
                        BrowserUnihexLoaderAsm.emit(jar),
                        BrowserUnihexLoaderNested1Asm.emit(jar),
                        BrowserUnihexLoaderNested2Asm.emit(jar, legacy, renderpearl),
                        BrowserUnihexLoaderNestedBrowserGlyphAsm.emit(jar),
                        BrowserUnihexLoaderNestedByteLinesAsm.emit(jar),
                        BrowserUnihexLoaderNestedIntLinesAsm.emit(jar),
                        BrowserUnihexLoaderNestedShortLinesAsm.emit(jar),
                        GaiusLightColumnAccessAsm.emit(jar)
                    };
                    LocalBridgeLock.verify(args[4], local);
                    emit(output, local);
                }
                emit(output, BrowserUnihexLoaderNestedTableGlyphAsm.emit(), GaiusClimateIndexAsm.emit(),
                        GaiusClimateIndexNestedCursorAsm.emit(), GaiusClimateSubTreeAsm.emit());
                if (!legacy) {
                    emit(output, GaiusMeshBlockAccessAsm.emit(), GaiusStateNeighbourTablesAsm.emit(), GaiusKernelSectionsAsm.emit());
                    if (!renderpearl) {
                        emit(output, GaiusWorldgenExport262Asm.emit(),
                                GaiusWorldgenExport262Nested1Asm.emit(), GaiusWorldgenExport262Nested2Asm.emit());
                    }
                }
            }
            default -> throw new IllegalArgumentException("Unknown browser bridge role: " + args[2]);
        }
    }

    private static void emit(Path output, byte[]... classes) throws IOException {
        for (byte[] bytes : classes) {
            String name = new ClassReader(bytes).getClassName();
            Path file = output.resolve(name + ".class");
            Files.createDirectories(file.getParent());
            Files.write(file, bytes);
        }
    }
}
