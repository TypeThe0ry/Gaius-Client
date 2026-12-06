package dev.gaius.tools.patches.mesh;

import static dev.gaius.tools.patches.support.ClientPatchSupport.find;
import static dev.gaius.tools.patches.support.ClientPatchSupport.read;
import static dev.gaius.tools.patches.support.ClientPatchSupport.writeComputeFrames;
import static org.objectweb.asm.Opcodes.ALOAD;
import static org.objectweb.asm.Opcodes.ARETURN;
import static org.objectweb.asm.Opcodes.ASTORE;
import static org.objectweb.asm.Opcodes.FLOAD;
import static org.objectweb.asm.Opcodes.ILOAD;
import static org.objectweb.asm.Opcodes.INVOKESTATIC;
import static org.objectweb.asm.Opcodes.INVOKEVIRTUAL;

import java.io.IOException;
import java.nio.file.Path;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.InsnList;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.VarInsnNode;

/**
 * Opt-in (-Dgaius.shader2=true, GAIUS_SHADER2=1 builds): tag terrain vertices with face normal and block id
 * for shader packs. Runs on the already patched BufferBuilder/SectionCompiler in {@code root}.
 */
public final class Shader2Patches {
    private static final String BITS = "dev/gaius/browser/Shader2Bits";
    private static final String STATE = "Lnet/minecraft/world/level/block/state/BlockState;";

    private Shader2Patches() {
    }

    public static void patch(String jar, Path root) throws IOException {
        patchBufferBuilder(jar, root.resolve("com/mojang/blaze3d/vertex/BufferBuilder.class"));
        patchSectionCompiler(jar, root.resolve("net/minecraft/client/renderer/chunk/SectionCompiler.class"));
        patchMinecraftTick(jar, root.resolve("net/minecraft/client/Minecraft.class"));
    }

    /** The class already written by an earlier patch for this target, else the original from the jar. */
    private static ClassNode load(String jar, Path file, String entry) throws IOException {
        return java.nio.file.Files.exists(file) ? read(file) : read(jar, entry);
    }

    private static void patchBufferBuilder(String jar, Path file) throws IOException {
        ClassNode node = load(jar, file, "com/mojang/blaze3d/vertex/BufferBuilder.class");
        var method = find(node, "addVertex", "(FFFIFFIIFFF)V");
        int patched = 0;
        for (AbstractInsnNode insn : method.instructions.toArray()) {
            if (insn.getOpcode() == INVOKESTATIC && insn instanceof MethodInsnNode call
                    && call.name.equals("putPackedUv") && call.desc.equals("(JI)V")
                    && insn.getPrevious() instanceof VarInsnNode load && load.getOpcode() == ILOAD && load.var == 8
                    && insn.getPrevious().getPrevious() != null) {
                // First putPackedUv after "ladd; iload 8" in the block-format branch: the terrain light.
                if (patched == 0) {
                    InsnList add = new InsnList();
                    add.add(new VarInsnNode(FLOAD, 9));
                    add.add(new VarInsnNode(FLOAD, 10));
                    add.add(new VarInsnNode(FLOAD, 11));
                    add.add(new MethodInsnNode(INVOKESTATIC, BITS, "tag", "(IFFF)I", false));
                    method.instructions.insertBefore(insn, add);
                }
                patched++;
            }
        }
        // Block format writes the light once; the entity branch writes uv1 (iload 7) and light (iload 8) too, so
        // only the first occurrence (block format) is tagged. Exactly two putPackedUv(iload 8) sites exist.
        if (patched != 2) {
            throw new IllegalStateException("BufferBuilder.addVertex light sites changed: " + patched);
        }
        method.maxStack += 6;
        writeComputeFrames(node, file);
    }

    /** Minecraft.runTick: service the page's shader-pack requests once per frame. */
    private static void patchMinecraftTick(String jar, Path file) throws IOException {
        ClassNode node = load(jar, file, "net/minecraft/client/Minecraft.class");
        var tick = find(node, "runTick", "(Z)V");
        int returns = 0;
        for (AbstractInsnNode insn : tick.instructions.toArray()) {
            if (insn.getOpcode() == org.objectweb.asm.Opcodes.RETURN) {
                tick.instructions.insertBefore(insn, new MethodInsnNode(INVOKESTATIC,
                        "dev/gaius/browser/Shader2Pack", "poll", "()V", false));
                returns++;
            }
        }
        if (returns == 0) {
            throw new IllegalStateException("Minecraft.runTick has no return");
        }
        tick.maxStack = Math.max(tick.maxStack, 2);
        writeComputeFrames(node, file);
    }

    private static void patchSectionCompiler(String jar, Path file) throws IOException {
        ClassNode node = load(jar, file, "net/minecraft/client/renderer/chunk/SectionCompiler.class");
        var compile = find(node, "compile", "(Lnet/minecraft/core/SectionPos;"
                + "Lnet/minecraft/client/renderer/chunk/RenderSectionRegion;"
                + "Lcom/mojang/blaze3d/vertex/VertexSorting;"
                + "Lnet/minecraft/client/renderer/SectionBufferBuilderPack;)"
                + "Lnet/minecraft/client/renderer/chunk/SectionCompiler$Results;");
        int states = 0, fluids = 0, returns = 0;
        for (AbstractInsnNode insn : compile.instructions.toArray()) {
            if (insn instanceof MethodInsnNode call && call.getOpcode() == INVOKEVIRTUAL
                    && call.name.equals("getBlockState")
                    && call.owner.equals("net/minecraft/client/renderer/chunk/RenderSectionRegion")
                    && insn.getNext() instanceof VarInsnNode store && store.getOpcode() == ASTORE) {
                InsnList add = new InsnList();
                add.add(new VarInsnNode(ALOAD, store.var));
                add.add(new MethodInsnNode(INVOKESTATIC, BITS, "block", "(" + STATE + ")V", false));
                compile.instructions.insert(store, add);
                states++;
            } else if (insn instanceof MethodInsnNode call && call.getOpcode() == INVOKEVIRTUAL
                    && call.name.equals("tesselate")
                    && call.owner.equals("net/minecraft/client/renderer/block/FluidRenderer")) {
                String desc = "(L" + call.owner + ";" + call.desc.substring(1);
                compile.instructions.set(call, new MethodInsnNode(INVOKESTATIC, BITS, "tesselate", desc, false));
                fluids++;
            } else if (insn.getOpcode() == ARETURN) {
                compile.instructions.insertBefore(insn, new MethodInsnNode(INVOKESTATIC, BITS, "end", "()V", false));
                returns++;
            }
        }
        if (states != 1 || fluids != 1 || returns != 1) {
            throw new IllegalStateException("SectionCompiler.compile hook sites changed: states=" + states
                    + " fluids=" + fluids + " returns=" + returns);
        }
        compile.instructions.insert(new MethodInsnNode(INVOKESTATIC, BITS, "begin", "()V", false));
        compile.maxStack += 3;
        writeComputeFrames(node, file);
    }
}
