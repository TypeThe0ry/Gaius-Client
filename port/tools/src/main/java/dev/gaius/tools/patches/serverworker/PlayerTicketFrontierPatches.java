package dev.gaius.tools.patches.serverworker;

import static dev.gaius.tools.patches.support.ModernPatchSupport.find;
import static dev.gaius.tools.patches.support.ModernPatchSupport.read;
import static dev.gaius.tools.patches.support.ModernPatchSupport.writeComputeFrames;

import dev.gaius.tools.HierarchyClassWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.FieldNode;
import org.objectweb.asm.tree.InsnList;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.tree.JumpInsnNode;
import org.objectweb.asm.tree.LabelNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.TypeInsnNode;
import org.objectweb.asm.tree.VarInsnNode;

/** Add a separate opt-in quota to the existing singleplayer ticket dispatcher. */
public final class PlayerTicketFrontierPatches implements Opcodes {
    private static final String SERVER = "net/minecraft/server/level/";
    private static final String QUEUE = SERVER + "ChunkTaskPriorityQueue";
    private static final String DISPATCHER = SERVER + "ChunkTaskDispatcher";
    private static final String THROTTLED = SERVER + "ThrottlingChunkTaskDispatcher";
    private static final String TASKS = QUEUE + "$TasksForChunk";
    private static final String POP = "()L" + TASKS + ";";
    private static final String WINDOW = "dev/gaius/browser/BrowserPlayerTicketFrontier";
    private static final String WINDOW_FIELD = "gaius$frontier";
    private static final String PRIORITY = "gaius$frontierPriority";
    private static final String LONG_SET = "it/unimi/dsi/fastutil/longs/LongSet";

    private PlayerTicketFrontierPatches() {
    }

    public static void apply(String jar, Path root) throws IOException {
        ClassNode queue = readCurrent(QUEUE, jar, root);
        ClassNode dispatcher = readCurrent(DISPATCHER, jar, root);
        ClassNode throttled = readCurrent(THROTTLED, jar, root);
        requireField(queue, "topPriorityQueueIndex", "I");
        requireField(dispatcher, "queue", "L" + QUEUE + ";");
        requireField(throttled, "maxChunksInExecution", "I");
        requireField(throttled, "chunkPositionsInExecution", "L" + LONG_SET + ";");
        if (!DISPATCHER.equals(throttled.superName)) {
            throw new IllegalStateException("Unexpected throttled dispatcher superclass");
        }
        MethodNode pop = find(throttled, "popTasks", POP);
        MethodNode release = find(throttled, "onRelease", "(J)V");
        find(throttled, "scheduleForExecution", "(L" + TASKS + ";)V");
        find(dispatcher, "popTasks", POP);
        requireCall(pop, DISPATCHER, "popTasks", POP);
        requireCall(release, LONG_SET, "remove", "(J)Z");

        // Keep queue state private; only the ticket dispatcher consumes this priority.
        MethodNode queuePriority = new MethodNode(ACC_FINAL | ACC_SYNTHETIC, PRIORITY, "()I", null, null);
        get(queuePriority.instructions, QUEUE, "topPriorityQueueIndex", "I");
        queuePriority.instructions.add(new InsnNode(IRETURN));
        queue.methods.add(queuePriority);
        MethodNode dispatcherPriority = new MethodNode(ACC_FINAL | ACC_SYNTHETIC, PRIORITY, "()I", null, null);
        get(dispatcherPriority.instructions, DISPATCHER, "queue", "L" + QUEUE + ";");
        invoke(dispatcherPriority.instructions, INVOKEVIRTUAL, QUEUE, PRIORITY, "()I");
        dispatcherPriority.instructions.add(new InsnNode(IRETURN));
        dispatcher.methods.add(dispatcherPriority);

        throttled.fields.add(new FieldNode(ACC_PRIVATE | ACC_SYNTHETIC, WINDOW_FIELD, "L" + WINDOW + ";", null, null));
        addPopBranch(pop);
        addReleaseHook(release);
        for (ClassNode node : new ClassNode[]{queue, dispatcher, throttled}) {
            writeComputeFrames(node, root.resolve(node.name + ".class"));
        }
    }

    private static void addPopBranch(MethodNode pop) {
        int window = pop.maxLocals++;
        int inExecution = pop.maxLocals++;
        int active = pop.maxLocals++;
        int baseLimit = pop.maxLocals++;
        int tasks = pop.maxLocals++;
        int pos = pop.maxLocals;
        pop.maxLocals += 2;
        LabelNode vanilla = new LabelNode();
        LabelNode ready = new LabelNode();
        LabelNode base = new LabelNode();
        LabelNode overflow = new LabelNode();
        LabelNode noWork = new LabelNode();
        InsnList code = new InsnList();
        invoke(code, INVOKESTATIC, WINDOW, "configuredSlots", "()I");
        get(code, THROTTLED, "maxChunksInExecution", "I");
        code.add(new VarInsnNode(ISTORE, baseLimit));
        code.add(new VarInsnNode(ILOAD, baseLimit));
        code.add(new JumpInsnNode(IF_ICMPLE, vanilla));
        get(code, THROTTLED, WINDOW_FIELD, "L" + WINDOW + ";");
        code.add(new VarInsnNode(ASTORE, window));
        code.add(new VarInsnNode(ALOAD, window));
        code.add(new JumpInsnNode(IFNONNULL, ready));
        code.add(new TypeInsnNode(NEW, WINDOW));
        code.add(new InsnNode(DUP));
        invoke(code, INVOKESPECIAL, WINDOW, "<init>", "()V");
        code.add(new VarInsnNode(ASTORE, window));
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new VarInsnNode(ALOAD, window));
        code.add(new FieldInsnNode(PUTFIELD, THROTTLED, WINDOW_FIELD, "L" + WINDOW + ";"));
        code.add(ready);
        get(code, THROTTLED, "chunkPositionsInExecution", "L" + LONG_SET + ";");
        code.add(new VarInsnNode(ASTORE, inExecution));
        code.add(new VarInsnNode(ALOAD, inExecution));
        code.add(new MethodInsnNode(INVOKEINTERFACE, LONG_SET, "size", "()I", true));
        code.add(new VarInsnNode(ISTORE, active));
        code.add(new VarInsnNode(ALOAD, window));
        code.add(new VarInsnNode(ILOAD, active));
        invoke(code, INVOKEVIRTUAL, WINDOW, "baseInExecution", "(I)I");
        code.add(new VarInsnNode(ILOAD, baseLimit));
        code.add(new JumpInsnNode(IF_ICMPLT, base));
        code.add(new VarInsnNode(ALOAD, window));
        code.add(new VarInsnNode(ALOAD, 0));
        invoke(code, INVOKEVIRTUAL, DISPATCHER, PRIORITY, "()I");
        code.add(new VarInsnNode(ILOAD, baseLimit));
        invoke(code, INVOKEVIRTUAL, WINDOW, "canAdmitExtra", "(II)Z");
        code.add(new JumpInsnNode(IFNE, overflow));
        code.add(new InsnNode(ACONST_NULL));
        code.add(new InsnNode(ARETURN));
        code.add(overflow);
        superPop(code);
        code.add(new VarInsnNode(ASTORE, tasks));
        code.add(new VarInsnNode(ALOAD, tasks));
        code.add(new JumpInsnNode(IFNULL, noWork));
        code.add(new VarInsnNode(ALOAD, tasks));
        invoke(code, INVOKEVIRTUAL, TASKS, "chunkPos", "()J");
        code.add(new VarInsnNode(LSTORE, pos));
        // A duplicate dispatcher submission must not reclassify an active base permit.
        code.add(new VarInsnNode(ALOAD, inExecution));
        code.add(new VarInsnNode(LLOAD, pos));
        code.add(new MethodInsnNode(INVOKEINTERFACE, LONG_SET, "contains", "(J)Z", true));
        code.add(new JumpInsnNode(IFNE, noWork));
        code.add(new VarInsnNode(ALOAD, window));
        code.add(new VarInsnNode(LLOAD, pos));
        code.add(new VarInsnNode(ILOAD, active));
        invoke(code, INVOKEVIRTUAL, WINDOW, "admitExtra", "(JI)V");
        code.add(noWork);
        code.add(new VarInsnNode(ALOAD, tasks));
        code.add(new InsnNode(ARETURN));
        code.add(base);
        superPop(code);
        code.add(new InsnNode(ARETURN));
        code.add(vanilla);
        pop.instructions.insert(code);
    }

    private static void addReleaseHook(MethodNode release) {
        InsnList code = new InsnList();
        LabelNode end = new LabelNode();
        get(code, THROTTLED, WINDOW_FIELD, "L" + WINDOW + ";");
        code.add(new JumpInsnNode(IFNULL, end));
        get(code, THROTTLED, WINDOW_FIELD, "L" + WINDOW + ";");
        code.add(new VarInsnNode(LLOAD, 1));
        invoke(code, INVOKEVIRTUAL, WINDOW, "release", "(J)V");
        code.add(end);
        release.instructions.insert(code);
    }

    private static void superPop(InsnList code) {
        code.add(new VarInsnNode(ALOAD, 0));
        invoke(code, INVOKESPECIAL, DISPATCHER, "popTasks", POP);
    }

    private static void get(InsnList code, String owner, String field, String desc) {
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new FieldInsnNode(GETFIELD, owner, field, desc));
    }

    private static void invoke(InsnList code, int op, String owner, String name, String desc) {
        code.add(new MethodInsnNode(op, owner, name, desc, false));
    }

    private static ClassNode readCurrent(String owner, String jar, Path root) throws IOException {
        Path file = root.resolve(owner + ".class");
        if (!Files.isRegularFile(file)) return read(jar, owner + ".class");
        ClassNode node = new ClassNode();
        new ClassReader(Files.readAllBytes(file)).accept(node, 0);
        return HierarchyClassWriter.source(node, jar);
    }

    private static void requireField(ClassNode node, String name, String desc) {
        if (node.fields.stream().noneMatch(field -> name.equals(field.name) && desc.equals(field.desc))) {
            throw new IllegalStateException("Missing " + node.name + "." + name + ":" + desc);
        }
    }

    private static void requireCall(MethodNode method, String owner, String name, String desc) {
        int count = 0;
        for (var insn : method.instructions) {
            if (insn instanceof MethodInsnNode call && owner.equals(call.owner)
                    && name.equals(call.name) && desc.equals(call.desc)) count++;
        }
        if (count != 1) throw new IllegalStateException("Expected one " + owner + "." + name + " in " + method.name);
    }
}
