package dev.gaius.tools.patches.worldgen;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.FieldNode;
import org.objectweb.asm.tree.FrameNode;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.tree.InsnList;
import org.objectweb.asm.tree.JumpInsnNode;
import org.objectweb.asm.tree.LabelNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.VarInsnNode;

/** 26.3 FEATURES status entry, rollback accessors, and server lifecycle hooks. */
public final class FeaturesStatusPatches {
    public static final String BUILD_PROPERTY = "gaius.features.kernel";
    public static final String BUILD_ENV = "GAIUS_FEATURES_KERNEL";
    private static final String TASKS = "net/minecraft/world/level/chunk/status/ChunkStatusTasks";
    private static final String REGION = "net/minecraft/server/level/WorldGenRegion";
    private static final String SERVER = "net/minecraft/server/MinecraftServer";
    private static final String CHUNK_GENERATOR = "net/minecraft/world/level/chunk/ChunkGenerator";
    private static final String CHUNK_ACCESS = "net/minecraft/world/level/chunk/ChunkAccess";
    private static final String PROTO_TICKS = "net/minecraft/world/ticks/ProtoChunkTicks";
    private static final String ACCESS = "dev/gaius/browser/kernel/worldgen/FeaturesRegionAccess263";
    private static final String HEIGHTMAP_ACCESS =
            "dev/gaius/browser/kernel/worldgen/FeaturesRollbackAccess263$HeightmapAccess";
    private static final String TICK_ACCESS =
            "dev/gaius/browser/kernel/worldgen/FeaturesRollbackAccess263$TickAccess";
    private static final String KERNEL = "dev/gaius/browser/kernel/worldgen/FeaturesStatus263";
    private static final String GENERATE = "(Lnet/minecraft/world/level/chunk/status/WorldGenContext;"
            + "Lnet/minecraft/world/level/chunk/status/ChunkStep;Lnet/minecraft/util/StaticCache2D;"
            + "Lnet/minecraft/world/level/chunk/ChunkAccess;)Ljava/util/concurrent/CompletableFuture;";
    private static final String DECORATE = "(Lnet/minecraft/world/level/WorldGenLevel;"
            + "Lnet/minecraft/world/level/chunk/ChunkAccess;Lnet/minecraft/world/level/StructureManager;)V";
    private static final String BORDER = "(Lnet/minecraft/server/level/WorldGenRegion;"
            + "Lnet/minecraft/world/level/chunk/ChunkAccess;)V";
    private static final String VANILLA = "gaius$generateFeaturesVanilla";

    private FeaturesStatusPatches() {
    }

    /** The production build remains byte-identical unless it includes the optional FEATURES kernel. */
    public static boolean buildEnabled() {
        String value = System.getProperty(BUILD_PROPERTY);
        if (value == null || value.isBlank()) value = System.getenv(BUILD_ENV);
        return "1".equals(value);
    }

    /** Adds owner-thread recovery and cleanup before each actual server stop path. */
    public static boolean patchShutdown(ClassNode node) {
        String server = "net/minecraft/server/MinecraftServer";
        if (node == null || !server.equals(node.name)) return false;
        MethodNode run = null;
        MethodNode poll = null;
        int methods = 0;
        int fields = 0;
        for (FieldNode field : node.fields) {
            if (!field.name.equals("stopped")) continue;
            if (!field.desc.equals("Z") || (field.access & Opcodes.ACC_STATIC) != 0) return false;
            fields++;
        }
        for (MethodNode method : node.methods) {
            int ownerPolls = 0;
            for (AbstractInsnNode instruction : method.instructions.toArray()) {
                if (!(instruction instanceof MethodInsnNode call)) continue;
                if (call.owner.equals(KERNEL) && (call.name.equals("closeServer") || call.name.equals("recoverLostPolls"))) return false;
                if (method.name.equals("pollTask") && call.owner.equals(server) && call.name.equals("pollTaskInternal")) {
                    if (call.getOpcode() != Opcodes.INVOKEVIRTUAL || !call.desc.equals("()Z")
                            || call.itf || !isThis(opcodeBefore(call))) return false;
                    ownerPolls++;
                }
            }
            if (method.name.equals("pollTask")) {
                if (poll != null || !method.desc.equals("()Z") || ownerPolls != 1
                        || (method.access & (Opcodes.ACC_STATIC | Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE)) != 0) return false;
                poll = method;
            }
            if (!method.name.equals("runServer")) continue;
            if (!method.desc.equals("()V")
                    || (method.access & (Opcodes.ACC_STATIC | Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE)) != 0) return false;
            run = method;
            methods++;
        }
        if (fields != 1 || methods != 1 || run == null || poll == null) return false;
        java.util.ArrayList<MethodInsnNode> calls = new java.util.ArrayList<>();
        for (AbstractInsnNode instruction : run.instructions.toArray()) {
            if (!(instruction instanceof MethodInsnNode call) || !call.name.equals("stopServer")) continue;
            if (call.getOpcode() != Opcodes.INVOKEVIRTUAL || !call.owner.equals(server)
                    || !call.desc.equals("()V") || call.itf) return false;
            AbstractInsnNode receiver = opcodeBefore(call);
            AbstractInsnNode stopped = opcodeBefore(receiver);
            AbstractInsnNode value = opcodeBefore(stopped);
            AbstractInsnNode target = opcodeBefore(value);
            AbstractInsnNode exitReceiver = opcodeAfter(call);
            AbstractInsnNode exit = opcodeAfter(exitReceiver);
            if (!isThis(receiver) || !(stopped instanceof FieldInsnNode field)
                    || field.getOpcode() != Opcodes.PUTFIELD || !field.owner.equals(server)
                    || !field.name.equals("stopped") || !field.desc.equals("Z")
                    || value == null || value.getOpcode() != Opcodes.ICONST_1 || !isThis(target)
                    || !isThis(exitReceiver) || !(exit instanceof MethodInsnNode finish)
                    || finish.getOpcode() != Opcodes.INVOKEVIRTUAL || !finish.owner.equals(server)
                    || !finish.name.equals("onServerExit") || !finish.desc.equals("()V") || finish.itf) return false;
            calls.add(call);
        }
        if (calls.size() != 3) return false;
        for (MethodInsnNode call : calls) {
            InsnList close = new InsnList();
            close.add(new VarInsnNode(Opcodes.ALOAD, 0));
            close.add(new MethodInsnNode(Opcodes.INVOKESTATIC, KERNEL, "closeServer",
                    "(L" + server + ";)V", false));
            run.instructions.insertBefore(opcodeBefore(call), close);
        }
        run.maxStack = Math.max(run.maxStack, 1);
        InsnList recover = new InsnList();
        recover.add(new VarInsnNode(Opcodes.ALOAD, 0));
        recover.add(new MethodInsnNode(Opcodes.INVOKESTATIC, KERNEL, "recoverLostPolls",
                "(L" + server + ";)V", false));
        poll.instructions.insertBefore(poll.instructions.getFirst(), recover);
        poll.maxStack = Math.max(poll.maxStack, 1);
        return true;
    }

    private static boolean isThis(AbstractInsnNode instruction) {
        return instruction instanceof VarInsnNode load && load.getOpcode() == Opcodes.ALOAD && load.var == 0;
    }

    private static AbstractInsnNode opcodeBefore(AbstractInsnNode instruction) {
        if (instruction == null) return null;
        do { instruction = instruction.getPrevious(); } while (instruction != null && instruction.getOpcode() < 0);
        return instruction;
    }

    private static AbstractInsnNode opcodeAfter(AbstractInsnNode instruction) {
        if (instruction == null) return null;
        do { instruction = instruction.getNext(); } while (instruction != null && instruction.getOpcode() < 0);
        return instruction;
    }

    private static void addInterface(ClassNode node, String name) {
        node.interfaces.add(name);
        if (node.signature != null) node.signature += "L" + name + ";";
    }

    /** Every shape must match before any optional class is written. */
    public static boolean patch(Path jar, Path outputRoot) throws IOException {
        ClassNode tasks = read(jar, outputRoot, TASKS);
        ClassNode region = read(jar, outputRoot, REGION);
        ClassNode chunkAccess = read(jar, outputRoot, CHUNK_ACCESS);
        ClassNode protoTicks = read(jar, outputRoot, PROTO_TICKS);
        ClassNode server = read(jar, outputRoot, SERVER);
        ClassNode chunkGenerator = read(jar, outputRoot, CHUNK_GENERATOR);
        if (!patchStatus(tasks) || !patchRegion(region) || !patchHeightmapRollback(chunkAccess)
                || !patchTickRollback(protoTicks) || !patchShutdown(server)
                || !FeaturesRangePatches.patchWithStatusAccess(chunkGenerator)) return false;
        write(tasks, outputRoot);
        write(region, outputRoot);
        write(chunkAccess, outputRoot);
        write(protoTicks, outputRoot);
        write(server, outputRoot);
        write(chunkGenerator, outputRoot);
        return true;
    }

    /** Applies only the status and rollback hooks in the browser patcher stage. */
    public static boolean patchStatusAndRollback(Path jar, Path outputRoot) throws IOException {
        ClassNode tasks = read(jar, outputRoot, TASKS);
        ClassNode region = read(jar, outputRoot, REGION);
        ClassNode chunkAccess = read(jar, outputRoot, CHUNK_ACCESS);
        ClassNode protoTicks = read(jar, outputRoot, PROTO_TICKS);
        ClassNode chunkGenerator = read(jar, outputRoot, CHUNK_GENERATOR);
        if (!patchStatus(tasks) || !patchRegion(region) || !patchHeightmapRollback(chunkAccess)
                || !patchTickRollback(protoTicks)
                || !FeaturesRangePatches.patchWithStatusAccess(chunkGenerator)) return false;
        write(tasks, outputRoot);
        write(region, outputRoot);
        write(chunkAccess, outputRoot);
        write(protoTicks, outputRoot);
        write(chunkGenerator, outputRoot);
        return true;
    }

    /** Applies only server shutdown cleanup in the server-worker patcher stage. */
    public static boolean patchShutdownOnly(Path jar, Path outputRoot) throws IOException {
        ClassNode server = read(jar, outputRoot, SERVER);
        if (!patchShutdown(server)) return false;
        write(server, outputRoot);
        return true;
    }

    /** Adds exact map-presence restoration for heightmaps only after verifying the 26.3 field shape. */
    public static boolean patchHeightmapRollback(ClassNode node) {
        if (node == null || !CHUNK_ACCESS.equals(node.name) || node.interfaces.contains(HEIGHTMAP_ACCESS)) return false;
        int maps = 0;
        int setters = 0;
        for (FieldNode field : node.fields) {
            if (!field.name.equals("heightmaps")) continue;
            if (!field.desc.equals("Ljava/util/Map;") || (field.access & Opcodes.ACC_STATIC) != 0) return false;
            maps++;
        }
        for (MethodNode method : node.methods) {
            if (method.name.equals("gaius$restoreHeightmap")) return false;
            if (method.name.equals("setHeightmap") && method.desc.equals(
                    "(Lnet/minecraft/world/level/levelgen/Heightmap$Types;[J)V")) setters++;
        }
        if (maps != 1 || setters != 1) return false;
        MethodNode restore = new MethodNode(Opcodes.ACC_PUBLIC, "gaius$restoreHeightmap",
                "(Lnet/minecraft/world/level/levelgen/Heightmap$Types;"
                        + "Lnet/minecraft/world/level/levelgen/Heightmap;[JZ)V", null, null);
        LabelNode remove = new LabelNode();
        restore.instructions.add(new VarInsnNode(Opcodes.ILOAD, 4));
        restore.instructions.add(new JumpInsnNode(Opcodes.IFEQ, remove));
        restore.instructions.add(new VarInsnNode(Opcodes.ALOAD, 0));
        restore.instructions.add(new FieldInsnNode(Opcodes.GETFIELD, CHUNK_ACCESS, "heightmaps", "Ljava/util/Map;"));
        restore.instructions.add(new VarInsnNode(Opcodes.ALOAD, 1));
        restore.instructions.add(new VarInsnNode(Opcodes.ALOAD, 2));
        restore.instructions.add(new MethodInsnNode(Opcodes.INVOKEINTERFACE, "java/util/Map", "put",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;", true));
        restore.instructions.add(new InsnNode(Opcodes.POP));
        restore.instructions.add(new VarInsnNode(Opcodes.ALOAD, 0));
        restore.instructions.add(new VarInsnNode(Opcodes.ALOAD, 1));
        restore.instructions.add(new VarInsnNode(Opcodes.ALOAD, 3));
        restore.instructions.add(new MethodInsnNode(Opcodes.INVOKEVIRTUAL, CHUNK_ACCESS, "setHeightmap",
                "(Lnet/minecraft/world/level/levelgen/Heightmap$Types;[J)V", false));
        restore.instructions.add(new InsnNode(Opcodes.RETURN));
        restore.instructions.add(remove);
        restore.instructions.add(new FrameNode(Opcodes.F_SAME, 0, null, 0, null));
        restore.instructions.add(new VarInsnNode(Opcodes.ALOAD, 0));
        restore.instructions.add(new FieldInsnNode(Opcodes.GETFIELD, CHUNK_ACCESS, "heightmaps", "Ljava/util/Map;"));
        restore.instructions.add(new VarInsnNode(Opcodes.ALOAD, 1));
        restore.instructions.add(new MethodInsnNode(Opcodes.INVOKEINTERFACE, "java/util/Map", "remove",
                "(Ljava/lang/Object;)Ljava/lang/Object;", true));
        restore.instructions.add(new InsnNode(Opcodes.POP));
        restore.instructions.add(new InsnNode(Opcodes.RETURN));
        restore.maxStack = 3;
        restore.maxLocals = 5;
        addInterface(node, HEIGHTMAP_ACCESS);
        node.methods.add(restore);
        return true;
    }

    /** Adds a precise inverse for one newly scheduled proto-chunk tick. */
    public static boolean patchTickRollback(ClassNode node) {
        if (node == null || !PROTO_TICKS.equals(node.name) || node.interfaces.contains(TICK_ACCESS)) return false;
        int tickLists = 0;
        int tickSets = 0;
        for (FieldNode field : node.fields) {
            if (field.name.equals("ticks")) {
                if (!field.desc.equals("Ljava/util/List;") || (field.access & Opcodes.ACC_STATIC) != 0) return false;
                tickLists++;
            } else if (field.name.equals("ticksPerPosition")) {
                if (!field.desc.equals("Ljava/util/Set;") || (field.access & Opcodes.ACC_STATIC) != 0) return false;
                tickSets++;
            }
        }
        for (MethodNode method : node.methods) {
            if (method.name.equals("gaius$removeScheduledTick")) return false;
        }
        if (tickLists != 1 || tickSets != 1) return false;
        MethodNode remove = new MethodNode(Opcodes.ACC_PUBLIC, "gaius$removeScheduledTick",
                "(Lnet/minecraft/world/ticks/SavedTick;)V", null, null);
        remove.instructions.add(new VarInsnNode(Opcodes.ALOAD, 0));
        remove.instructions.add(new FieldInsnNode(Opcodes.GETFIELD, PROTO_TICKS, "ticksPerPosition", "Ljava/util/Set;"));
        remove.instructions.add(new VarInsnNode(Opcodes.ALOAD, 1));
        remove.instructions.add(new MethodInsnNode(Opcodes.INVOKEINTERFACE, "java/util/Set", "remove",
                "(Ljava/lang/Object;)Z", true));
        remove.instructions.add(new InsnNode(Opcodes.POP));
        remove.instructions.add(new VarInsnNode(Opcodes.ALOAD, 0));
        remove.instructions.add(new FieldInsnNode(Opcodes.GETFIELD, PROTO_TICKS, "ticks", "Ljava/util/List;"));
        remove.instructions.add(new VarInsnNode(Opcodes.ALOAD, 1));
        remove.instructions.add(new MethodInsnNode(Opcodes.INVOKEINTERFACE, "java/util/List", "remove",
                "(Ljava/lang/Object;)Z", true));
        remove.instructions.add(new InsnNode(Opcodes.POP));
        remove.instructions.add(new InsnNode(Opcodes.RETURN));
        remove.maxStack = 2;
        remove.maxLocals = 2;
        addInterface(node, TICK_ACCESS);
        node.methods.add(remove);
        return true;
    }

    /** False leaves the input unchanged; the renamed vanilla method keeps its complete body. */
    public static boolean patchStatus(ClassNode node) {
        if (node == null || !TASKS.equals(node.name)) return false;
        MethodNode original = null;
        int matches = 0;
        for (MethodNode method : node.methods) {
            if (method.name.equals(VANILLA)) return false;
            if (!method.name.equals("generateFeatures")) continue;
            if (!method.desc.equals(GENERATE)
                    || (method.access & (Opcodes.ACC_PUBLIC | Opcodes.ACC_STATIC))
                            != (Opcodes.ACC_PUBLIC | Opcodes.ACC_STATIC)
                    || (method.access & (Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE)) != 0) return false;
            original = method;
            matches++;
        }
        if (matches != 1 || original == null) return false;
        int decorations = 0;
        int borders = 0;
        for (AbstractInsnNode instruction : original.instructions.toArray()) {
            if (!(instruction instanceof MethodInsnNode call)) continue;
            if (call.name.equals("applyBiomeDecoration")) {
                if (call.getOpcode() != Opcodes.INVOKEVIRTUAL
                        || !call.owner.equals("net/minecraft/world/level/chunk/ChunkGenerator")
                        || !call.desc.equals(DECORATE)) return false;
                decorations++;
            }
            if (call.name.equals("generateBorderTicks")) {
                if (call.getOpcode() != Opcodes.INVOKESTATIC
                        || !call.owner.equals("net/minecraft/world/level/levelgen/blending/Blender")
                        || !call.desc.equals(BORDER)) return false;
                borders++;
            }
        }
        if (decorations != 1 || borders != 1) return false;
        MethodNode wrapper = new MethodNode(original.access, "generateFeatures", GENERATE, original.signature,
                original.exceptions == null ? null : original.exceptions.toArray(String[]::new));
        for (int i = 0; i < 4; i++) wrapper.instructions.add(new VarInsnNode(Opcodes.ALOAD, i));
        wrapper.instructions.add(new MethodInsnNode(Opcodes.INVOKESTATIC, KERNEL, "generate", GENERATE, false));
        wrapper.instructions.add(new InsnNode(Opcodes.DUP));
        LabelNode vanilla = new LabelNode();
        wrapper.instructions.add(new JumpInsnNode(Opcodes.IFNULL, vanilla));
        wrapper.instructions.add(new InsnNode(Opcodes.ARETURN));
        wrapper.instructions.add(vanilla);
        wrapper.instructions.add(new FrameNode(Opcodes.F_SAME1, 0, null, 1,
                new Object[] {"java/util/concurrent/CompletableFuture"}));
        wrapper.instructions.add(new InsnNode(Opcodes.POP));
        for (int i = 0; i < 4; i++) wrapper.instructions.add(new VarInsnNode(Opcodes.ALOAD, i));
        wrapper.instructions.add(new MethodInsnNode(Opcodes.INVOKESTATIC, TASKS, VANILLA, GENERATE, false));
        wrapper.instructions.add(new InsnNode(Opcodes.ARETURN));
        wrapper.maxStack = 4;
        wrapper.maxLocals = 4;
        original.name = VANILLA;
        node.methods.add(wrapper);
        return true;
    }

    /** False leaves the region unchanged; a missing runtime counter declines snapshot capture. */
    public static boolean patchRegion(ClassNode node) {
        if (node == null || !REGION.equals(node.name) || node.interfaces.contains(ACCESS)) return false;
        int fields = 0;
        int randomFields = 0;
        FieldNode randomField = null;
        for (FieldNode field : node.fields) {
            if (field.name.equals("random")) {
                if (!field.desc.equals("Lnet/minecraft/util/RandomSource;")
                        || (field.access & Opcodes.ACC_STATIC) != 0) return false;
                randomFields++;
                randomField = field;
            }
            if (!field.name.equals("subTickCount")) continue;
            if (!field.desc.equals("Ljava/util/concurrent/atomic/AtomicLong;")
                    || (field.access & Opcodes.ACC_STATIC) != 0) return false;
            fields++;
        }
        if (fields != 1 || randomFields != 1 || randomField == null) return false;
        for (MethodNode method : node.methods) {
            if (method.name.equals("gaius$subTickCount") || method.name.equals("gaius$setSubTickCount")
                    || method.name.equals("gaius$regionRandom")
                    || method.name.equals("gaius$setRegionRandom")) return false;
        }
        MethodNode getter = new MethodNode(Opcodes.ACC_PUBLIC, "gaius$subTickCount", "()J", null, null);
        getter.instructions.add(new VarInsnNode(Opcodes.ALOAD, 0));
        getter.instructions.add(new FieldInsnNode(Opcodes.GETFIELD, REGION, "subTickCount",
                "Ljava/util/concurrent/atomic/AtomicLong;"));
        getter.instructions.add(new InsnNode(Opcodes.DUP));
        LabelNode present = new LabelNode();
        getter.instructions.add(new JumpInsnNode(Opcodes.IFNONNULL, present));
        getter.instructions.add(new InsnNode(Opcodes.POP));
        getter.instructions.add(new org.objectweb.asm.tree.LdcInsnNode(-1L));
        getter.instructions.add(new InsnNode(Opcodes.LRETURN));
        getter.instructions.add(present);
        getter.instructions.add(new FrameNode(Opcodes.F_SAME1, 0, null, 1,
                new Object[] {"java/util/concurrent/atomic/AtomicLong"}));
        getter.instructions.add(new MethodInsnNode(Opcodes.INVOKEVIRTUAL, "java/util/concurrent/atomic/AtomicLong",
                "get", "()J", false));
        getter.instructions.add(new InsnNode(Opcodes.LRETURN));
        getter.maxStack = 2;
        getter.maxLocals = 1;
        node.methods.add(getter);
        MethodNode counterSetter = new MethodNode(Opcodes.ACC_PUBLIC, "gaius$setSubTickCount", "(J)V", null, null);
        LabelNode counterPresent = new LabelNode();
        LabelNode nonnegative = new LabelNode();
        counterSetter.instructions.add(new VarInsnNode(Opcodes.LLOAD, 1));
        counterSetter.instructions.add(new InsnNode(Opcodes.LCONST_0));
        counterSetter.instructions.add(new InsnNode(Opcodes.LCMP));
        counterSetter.instructions.add(new JumpInsnNode(Opcodes.IFGE, nonnegative));
        counterSetter.instructions.add(new org.objectweb.asm.tree.TypeInsnNode(Opcodes.NEW, "java/lang/IllegalArgumentException"));
        counterSetter.instructions.add(new InsnNode(Opcodes.DUP));
        counterSetter.instructions.add(new org.objectweb.asm.tree.LdcInsnNode("negative FEATURES subtick count"));
        counterSetter.instructions.add(new MethodInsnNode(Opcodes.INVOKESPECIAL, "java/lang/IllegalArgumentException",
                "<init>", "(Ljava/lang/String;)V", false));
        counterSetter.instructions.add(new InsnNode(Opcodes.ATHROW));
        counterSetter.instructions.add(nonnegative);
        counterSetter.instructions.add(new FrameNode(Opcodes.F_SAME, 0, null, 0, null));
        counterSetter.instructions.add(new VarInsnNode(Opcodes.ALOAD, 0));
        counterSetter.instructions.add(new FieldInsnNode(Opcodes.GETFIELD, REGION, "subTickCount",
                "Ljava/util/concurrent/atomic/AtomicLong;"));
        counterSetter.instructions.add(new InsnNode(Opcodes.DUP));
        counterSetter.instructions.add(new JumpInsnNode(Opcodes.IFNONNULL, counterPresent));
        counterSetter.instructions.add(new InsnNode(Opcodes.POP));
        counterSetter.instructions.add(new org.objectweb.asm.tree.TypeInsnNode(Opcodes.NEW, "java/lang/IllegalStateException"));
        counterSetter.instructions.add(new InsnNode(Opcodes.DUP));
        counterSetter.instructions.add(new org.objectweb.asm.tree.LdcInsnNode("missing FEATURES subtick counter"));
        counterSetter.instructions.add(new MethodInsnNode(Opcodes.INVOKESPECIAL, "java/lang/IllegalStateException",
                "<init>", "(Ljava/lang/String;)V", false));
        counterSetter.instructions.add(new InsnNode(Opcodes.ATHROW));
        counterSetter.instructions.add(counterPresent);
        counterSetter.instructions.add(new FrameNode(Opcodes.F_SAME1, 0, null, 1,
                new Object[] {"java/util/concurrent/atomic/AtomicLong"}));
        counterSetter.instructions.add(new VarInsnNode(Opcodes.LLOAD, 1));
        counterSetter.instructions.add(new MethodInsnNode(Opcodes.INVOKEVIRTUAL, "java/util/concurrent/atomic/AtomicLong",
                "set", "(J)V", false));
        counterSetter.instructions.add(new InsnNode(Opcodes.RETURN));
        counterSetter.maxLocals = 3;
        counterSetter.maxStack = 4;
        node.methods.add(counterSetter);
        // The original source is temporarily wrapped for prefix observation, then restored by the caller.
        randomField.access &= ~Opcodes.ACC_FINAL;
        MethodNode randomGetter = new MethodNode(Opcodes.ACC_PUBLIC, "gaius$regionRandom",
                "()Lnet/minecraft/util/RandomSource;", null, null);
        randomGetter.instructions.add(new VarInsnNode(Opcodes.ALOAD, 0));
        randomGetter.instructions.add(new FieldInsnNode(Opcodes.GETFIELD, REGION, "random",
                "Lnet/minecraft/util/RandomSource;"));
        randomGetter.instructions.add(new InsnNode(Opcodes.ARETURN));
        randomGetter.maxLocals = 1;
        randomGetter.maxStack = 1;
        node.methods.add(randomGetter);
        MethodNode randomSetter = new MethodNode(Opcodes.ACC_PUBLIC, "gaius$setRegionRandom",
                "(Lnet/minecraft/util/RandomSource;)V", null, null);
        LabelNode done = new LabelNode();
        randomSetter.instructions.add(new VarInsnNode(Opcodes.ALOAD, 1));
        randomSetter.instructions.add(new JumpInsnNode(Opcodes.IFNULL, done));
        randomSetter.instructions.add(new VarInsnNode(Opcodes.ALOAD, 0));
        randomSetter.instructions.add(new VarInsnNode(Opcodes.ALOAD, 1));
        randomSetter.instructions.add(new FieldInsnNode(Opcodes.PUTFIELD, REGION, "random",
                "Lnet/minecraft/util/RandomSource;"));
        randomSetter.instructions.add(done);
        randomSetter.instructions.add(new FrameNode(Opcodes.F_SAME, 0, null, 0, null));
        randomSetter.instructions.add(new InsnNode(Opcodes.RETURN));
        randomSetter.maxLocals = 2;
        randomSetter.maxStack = 2;
        node.methods.add(randomSetter);
        addInterface(node, ACCESS);
        return true;
    }

    private static ClassNode read(Path jar, Path outputRoot, String name) throws IOException {
        Path overlay = outputRoot.resolve(name + ".class");
        byte[] bytes;
        if (Files.isRegularFile(overlay)) {
            bytes = Files.readAllBytes(overlay);
        } else {
            try (ZipFile zip = new ZipFile(jar.toFile())) {
                var entry = zip.getEntry(name + ".class");
                if (entry == null) throw new IOException("Missing FEATURES seam class: " + name);
                try (var stream = zip.getInputStream(entry)) {
                    bytes = stream.readAllBytes();
                }
            }
        }
        ClassNode node = new ClassNode();
        new ClassReader(bytes).accept(node, 0);
        return node;
    }

    private static void write(ClassNode node, Path outputRoot) throws IOException {
        ClassWriter writer = new ClassWriter(0);
        node.accept(writer);
        Path path = outputRoot.resolve(node.name + ".class");
        Files.createDirectories(path.getParent());
        Files.write(path, writer.toByteArray());
    }
}
