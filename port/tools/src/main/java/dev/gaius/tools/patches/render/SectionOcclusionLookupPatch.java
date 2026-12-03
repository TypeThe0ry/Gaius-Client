package dev.gaius.tools.patches.render;

import static dev.gaius.tools.patches.support.ClientPatchSupport.find;
import static dev.gaius.tools.patches.support.ClientPatchSupport.nextOpcode;
import static org.objectweb.asm.Opcodes.ALOAD;
import static org.objectweb.asm.Opcodes.ASTORE;
import static org.objectweb.asm.Opcodes.GOTO;
import static org.objectweb.asm.Opcodes.IFEQ;
import static org.objectweb.asm.Opcodes.IFNONNULL;
import static org.objectweb.asm.Opcodes.ILOAD;
import static org.objectweb.asm.Opcodes.INVOKEVIRTUAL;
import static org.objectweb.asm.Opcodes.LLOAD;

import java.util.Arrays;
import java.util.List;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.InsnList;
import org.objectweb.asm.tree.JumpInsnNode;
import org.objectweb.asm.tree.LabelNode;
import org.objectweb.asm.tree.LookupSwitchInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.TableSwitchInsnNode;
import org.objectweb.asm.tree.VarInsnNode;

/** 26.3 only: don't fetch a neighbor that the path's direction mask already rejects. */
final class SectionOcclusionLookupPatch {
    private static final String GRAPH = "net/minecraft/client/renderer/SectionOcclusionGraph";
    private static final String SECTION =
            "Lnet/minecraft/client/renderer/chunk/SectionRenderDispatcher$RenderSection;";
    private static final String DIRECTION = "net/minecraft/core/Direction";
    private static final String DIR = "L" + DIRECTION + ";";

    private SectionOcclusionLookupPatch() {
    }

    static void hoistBacktrackGuard(ClassNode node) {
        var method = find(node, "runUpdates", "(L" + GRAPH + "$GraphStorage;"
                + "Lnet/minecraft/world/phys/Vec3;Ljava/util/Queue;ZLjava/util/function/Consumer;"
                + "Lit/unimi/dsi/fastutil/longs/LongOpenHashSet;"
                + "Lit/unimi/dsi/fastutil/longs/LongOpenHashSet;)V");
        List<AbstractInsnNode> code = Arrays.stream(method.instructions.toArray())
                .filter(insn -> insn.getOpcode() >= 0).toList();
        int relative = -1;
        for (int i = 0; i < code.size(); i++) {
            if (call(code.get(i), GRAPH, "getRelativeFrom", "(J" + SECTION + DIR + ")" + SECTION)) {
                require(relative < 0);
                relative = i;
            }
        }
        // Verify the two adjacent tests, their empty-stack boundaries, and their shared continue.
        // Original: relative = lookup(...); if (relative == null) continue;
        //           if (smartCull && node.hasDirection(dir.getOpposite())) continue;
        int start = relative - 4;
        require(start > 0 && start + 17 < code.size() && method.tryCatchBlocks.isEmpty());
        List<AbstractInsnNode> block = code.subList(start, start + 18);
        require(local(block.get(0), ALOAD, 0) && local(block.get(1), LLOAD, 9)
                && local(block.get(2), ALOAD, 13) && local(block.get(3), ALOAD, 22)
                && local(block.get(5), ASTORE, 23) && local(block.get(6), ALOAD, 23)
                && local(block.get(9), ILOAD, 4) && local(block.get(11), ALOAD, 12)
                && local(block.get(12), ALOAD, 22)
                && call(block.get(13), DIRECTION, "getOpposite", "()" + DIR)
                && call(block.get(14), GRAPH + "$Node", "hasDirection", "(" + DIR + ")Z"));
        var nonNull = branch(block.get(7), IFNONNULL);
        var skipNull = branch(block.get(8), GOTO);
        var notSmart = branch(block.get(10), IFEQ);
        var notBacktrack = branch(block.get(15), IFEQ);
        var skipBacktrack = branch(block.get(16), GOTO);
        require(nextOpcode(nonNull.label) == block.get(9)
                && nextOpcode(notSmart.label) == block.get(17)
                && nextOpcode(notBacktrack.label) == block.get(17)
                && skipNull.label == skipBacktrack.label
                && !block.contains(nextOpcode(skipNull.label)));
        var interior = block.subList(0, 17);
        for (var insn : code) {
            require(!(insn instanceof TableSwitchInsnNode || insn instanceof LookupSwitchInsnNode));
            if (insn instanceof JumpInsnNode jump && jump != nonNull) {
                require(!interior.contains(nextOpcode(jump.label)));
            }
        }

        // Move only opcodes (not line/local metadata). The caller recomputes frames.
        InsnList guard = new InsnList();
        for (var insn : block.subList(9, 17)) {
            method.instructions.remove(insn);
            guard.add(insn);
        }
        nonNull.label = notSmart.label;
        LabelNode lookup = new LabelNode();
        notSmart.label = lookup;
        notBacktrack.label = lookup;
        guard.add(lookup);
        method.instructions.insertBefore(block.get(0), guard);
    }

    private static boolean call(AbstractInsnNode insn, String owner, String name, String desc) {
        return insn instanceof MethodInsnNode call && call.getOpcode() == INVOKEVIRTUAL
                && call.owner.equals(owner) && call.name.equals(name) && call.desc.equals(desc);
    }

    private static boolean local(AbstractInsnNode insn, int opcode, int index) {
        return insn instanceof VarInsnNode var && var.getOpcode() == opcode && var.var == index;
    }

    private static JumpInsnNode branch(AbstractInsnNode insn, int opcode) {
        require(insn instanceof JumpInsnNode && insn.getOpcode() == opcode);
        return (JumpInsnNode) insn;
    }

    private static void require(boolean matches) {
        if (!matches) {
            throw new IllegalStateException("26.3 SectionOcclusionGraph.runUpdates backtrack guard shape changed");
        }
    }
}
