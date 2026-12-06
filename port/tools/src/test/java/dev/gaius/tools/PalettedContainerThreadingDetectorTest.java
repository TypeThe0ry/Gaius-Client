package dev.gaius.tools;

import dev.gaius.tools.patches.storage.ModernStoragePatches;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.zip.ZipFile;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.MethodNode;

/** Checks the patch against each locally prepared named client archive. */
public final class PalettedContainerThreadingDetectorTest {
    private static final String CONTAINER = "net/minecraft/world/level/chunk/PalettedContainer.class";

    public static void main(String[] args) throws Exception {
        if (args.length != 2) {
            throw new IllegalArgumentException("Usage: PalettedContainerThreadingDetectorTest INPUT_JAR OUTPUT_ROOT");
        }
        Path root = Path.of(args[1]);
        byte[] baseline;
        try (ZipFile zip = new ZipFile(args[0]); var in = zip.getInputStream(zip.getEntry(CONTAINER))) {
            baseline = in.readAllBytes();
        }
        var before = PatchTargets.read(baseline);
        ModernStoragePatches.patchPalettedContainerThreadingDetector(args[0], root);
        var after = PatchTargets.read(Files.readAllBytes(root.resolve(CONTAINER)));
        require(before.fields.removeIf(f -> f.name.equals("threadingDetector")), "baseline field missing");
        require(before.fields.stream().map(f -> f.access + f.name + f.desc).toList().equals(
                after.fields.stream().map(f -> f.access + f.name + f.desc).toList()), "field layout mismatch");
        require(before.methods.size() == after.methods.size(), "method count mismatch");
        int constructors = 0;
        int guards = 0;
        for (int i = 0; i < before.methods.size(); i++) {
            MethodNode original = before.methods.get(i);
            MethodNode patched = after.methods.get(i);
            require(original.name.equals(patched.name) && original.desc.equals(patched.desc)
                    && original.access == patched.access, "member changed: " + original.name);
            var opcodes = Arrays.stream(original.instructions.toArray()).filter(n -> n.getOpcode() >= 0).toList();
            if (original.name.equals("<init>")) {
                // The six-bytecode allocation after Object.<init> is the only constructor edit.
                require(opcodes.get(7) instanceof FieldInsnNode field && field.name.equals("threadingDetector"),
                        "constructor fixture shape changed");
                opcodes.subList(2, 8).forEach(original.instructions::remove);
                constructors++;
            } else if (original.name.equals("acquire") || original.name.equals("release")) {
                var actual = Arrays.stream(patched.instructions.toArray()).mapToInt(AbstractInsnNode::getOpcode)
                        .filter(opcode -> opcode >= 0).toArray();
                require(Arrays.equals(actual, new int[] {Opcodes.RETURN}), "guard still executes: " + original.name);
                guards++;
                continue;
            }
            require(PatchTargets.methodHash(original).equals(PatchTargets.methodHash(patched)),
                    "unexpected bytecode change: " + original.name + original.desc);
        }
        require(constructors == 3 && guards == 2, "missing constructors or guards");
        System.out.println("PASS PalettedContainer: 3 constructor edits, 2 return-only methods, all other method hashes equal");
    }

    private static void require(boolean ok, String message) {
        if (!ok) {
            throw new AssertionError(message);
        }
    }
}
