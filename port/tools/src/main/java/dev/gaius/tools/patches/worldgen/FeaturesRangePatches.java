package dev.gaius.tools.patches.worldgen;

import java.util.ArrayList;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.FieldNode;
import org.objectweb.asm.tree.FrameNode;
import org.objectweb.asm.tree.IincInsnNode;
import org.objectweb.asm.tree.InsnList;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.tree.JumpInsnNode;
import org.objectweb.asm.tree.LabelNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.TypeInsnNode;
import org.objectweb.asm.tree.VarInsnNode;

/** Adds a ranged copy of the unchanged decoration method after checking its loop shape. */
public final class FeaturesRangePatches {
    private static final String DECORATE = "(Lnet/minecraft/world/level/WorldGenLevel;"
            + "Lnet/minecraft/world/level/chunk/ChunkAccess;Lnet/minecraft/world/level/StructureManager;)V";
    private static final String RANGE = DECORATE.substring(0, DECORATE.length() - 2) + "II)V";
    private static final String ACCESS = "dev/gaius/browser/kernel/worldgen/FeaturesRangeAccess263";

    private FeaturesRangePatches() {
    }

    /** False leaves the input untouched when the optional seam cannot be verified. */
    public static boolean patch(ClassNode node) {
        return patch(node, false);
    }

    /** Adds the status candidate's list accessor only when its additional field shape is verified. */
    public static boolean patchWithStatusAccess(ClassNode node) {
        if (node != null && node.interfaces.contains(ACCESS)) {
            if (!node.name.equals("net/minecraft/world/level/chunk/ChunkGenerator")) return false;
            int fields = 0;
            int ranges = 0;
            for (FieldNode field : node.fields) {
                if (!field.name.equals("featuresPerStep")) continue;
                if (!field.desc.equals("Ljava/util/function/Supplier;") || (field.access & Opcodes.ACC_STATIC) != 0) return false;
                fields++;
            }
            for (MethodNode method : node.methods) {
                if (method.name.equals("gaius$featuresPerStep")) return false;
                if (!method.name.equals("gaius$applyBiomeDecorationRange")) continue;
                if (!method.desc.equals(RANGE) || (method.access & Opcodes.ACC_PUBLIC) == 0
                        || (method.access & (Opcodes.ACC_STATIC | Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE)) != 0) return false;
                ranges++;
            }
            if (fields != 1 || ranges != 1) return false;
            node.methods.add(featuresGetter(node.name));
            return true;
        }
        return patch(node, true);
    }

    private static boolean patch(ClassNode node, boolean statusAccess) {
        if (node == null || node.interfaces.contains(ACCESS)) return false;
        if (statusAccess) {
            if (!node.name.equals("net/minecraft/world/level/chunk/ChunkGenerator")) return false;
            int fields = 0;
            for (FieldNode field : node.fields) {
                if (field.name.equals("featuresPerStep")) {
                    if (!field.desc.equals("Ljava/util/function/Supplier;") || (field.access & Opcodes.ACC_STATIC) != 0) {
                        return false;
                    }
                    fields++;
                }
            }
            if (fields != 1) return false;
        }
        ClassWriter saved = new ClassWriter(0);
        node.accept(saved);
        ClassNode expanded = new ClassNode();
        new ClassReader(saved.toByteArray()).accept(expanded, ClassReader.EXPAND_FRAMES);
        MethodNode range = null;
        for (MethodNode method : expanded.methods) {
            if (method.name.equals("applyBiomeDecoration") && method.desc.equals(DECORATE)) range = method;
            if (method.name.equals("gaius$applyBiomeDecorationRange")
                    || (statusAccess && method.name.equals("gaius$featuresPerStep"))) return false;
        }
        if (range == null || (range.access & Opcodes.ACC_STATIC) != 0) return false;
        VarInsnNode initial = null;
        VarInsnNode limit = null;
        int initialCount = 0;
        int limitCount = 0;
        for (AbstractInsnNode instruction : range.instructions.toArray()) {
            if (!(instruction instanceof VarInsnNode variable)) continue;
            AbstractInsnNode previous = previous(variable);
            if (variable.getOpcode() == Opcodes.ISTORE && variable.var == 18
                    && previous != null && previous.getOpcode() == Opcodes.ICONST_0) {
                initial = variable;
                initialCount++;
            }
            if (variable.getOpcode() == Opcodes.ISTORE && variable.var == 17
                    && previous instanceof MethodInsnNode call && call.owner.equals("java/lang/Math")
                    && call.name.equals("max") && call.desc.equals("(II)I")) {
                limit = variable;
                limitCount++;
            }
        }
        if (initialCount != 1 || limitCount != 1) return false;
        AbstractInsnNode condition = next(initial);
        AbstractInsnNode upper = condition == null ? null : next(condition);
        AbstractInsnNode branch = upper == null ? null : next(upper);
        if (!(condition instanceof VarInsnNode counter) || counter.getOpcode() != Opcodes.ILOAD || counter.var != 18
                || !(upper instanceof VarInsnNode bound) || bound.getOpcode() != Opcodes.ILOAD || bound.var != 17
                || branch == null || branch.getOpcode() != Opcodes.IF_ICMPGE) return false;
        // Preserve the full original method and its exception tables. Two new int arguments precede its locals.
        for (AbstractInsnNode instruction : range.instructions.toArray()) {
            if (instruction instanceof VarInsnNode variable && variable.var >= 4) variable.var += 2;
            if (instruction instanceof IincInsnNode increment && increment.var >= 4) increment.var += 2;
            if (instruction instanceof FrameNode frame) {
                if (frame.type != Opcodes.F_NEW || frame.local == null || frame.local.size() < 4) return false;
                frame.local = new ArrayList<>(frame.local);
                frame.local.add(4, Opcodes.INTEGER);
                frame.local.add(5, Opcodes.INTEGER);
            }
        }
        range.instructions.set(previous(initial), new VarInsnNode(Opcodes.ILOAD, 4));
        InsnList cap = new InsnList();
        cap.add(new VarInsnNode(Opcodes.ILOAD, 5));
        cap.add(new MethodInsnNode(Opcodes.INVOKESTATIC, "java/lang/Math", "min", "(II)I", false));
        range.instructions.insertBefore(limit, cap);
        if (range.localVariables != null) range.localVariables.forEach(local -> { if (local.index >= 4) local.index += 2; });
        range.visibleLocalVariableAnnotations = null;
        range.invisibleLocalVariableAnnotations = null;
        range.name = "gaius$applyBiomeDecorationRange";
        range.desc = RANGE;
        range.signature = null;
        range.parameters = null;
        range.maxLocals += 2;
        range.maxStack = Math.max(range.maxStack, 2);
        node.methods.add(range);
        if (statusAccess) node.methods.add(featuresGetter(node.name));
        node.interfaces.add(ACCESS);
        return true;
    }

    private static MethodNode featuresGetter(String owner) {
        MethodNode getter = new MethodNode(Opcodes.ACC_PUBLIC, "gaius$featuresPerStep", "()Ljava/util/List;",
                "()Ljava/util/List<Lnet/minecraft/world/level/biome/FeatureSorter$StepFeatureData;>;", null);
        LabelNode present = new LabelNode();
        getter.instructions.add(new VarInsnNode(Opcodes.ALOAD, 0));
        getter.instructions.add(new FieldInsnNode(Opcodes.GETFIELD, owner, "featuresPerStep", "Ljava/util/function/Supplier;"));
        getter.instructions.add(new InsnNode(Opcodes.DUP));
        getter.instructions.add(new JumpInsnNode(Opcodes.IFNONNULL, present));
        getter.instructions.add(new InsnNode(Opcodes.POP));
        getter.instructions.add(new InsnNode(Opcodes.ACONST_NULL));
        getter.instructions.add(new InsnNode(Opcodes.ARETURN));
        getter.instructions.add(present);
        getter.instructions.add(new FrameNode(Opcodes.F_SAME1, 0, null, 1, new Object[] {"java/util/function/Supplier"}));
        getter.instructions.add(new MethodInsnNode(Opcodes.INVOKEINTERFACE, "java/util/function/Supplier", "get", "()Ljava/lang/Object;", true));
        getter.instructions.add(new TypeInsnNode(Opcodes.CHECKCAST, "java/util/List"));
        getter.instructions.add(new InsnNode(Opcodes.ARETURN));
        getter.maxLocals = 1;
        getter.maxStack = 2;
        return getter;
    }

    private static AbstractInsnNode previous(AbstractInsnNode instruction) {
        AbstractInsnNode result = instruction.getPrevious();
        while (result != null && result.getOpcode() < 0) result = result.getPrevious();
        return result;
    }

    private static AbstractInsnNode next(AbstractInsnNode instruction) {
        AbstractInsnNode result = instruction.getNext();
        while (result != null && result.getOpcode() < 0) result = result.getNext();
        return result;
    }
}
