package dev.gaius.tools.patches.render;

import static org.objectweb.asm.Opcodes.*;

import dev.gaius.tools.HierarchyClassWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import org.objectweb.asm.tree.*;

/** 26.3 only. The cached path is derived from the original extraction, not a second grouping algorithm. */
final class ChunkDrawDescriptorPatches {
    private static final String RENDERER = RenderpearlTerrainPatches.LEVEL_RENDERER;
    private static final String DISPATCHER = RenderpearlTerrainPatches.SECTION_RENDER_DISPATCHER;
    private static final String COMPILED = "net/minecraft/client/renderer/chunk/CompiledSectionMesh";
    private static final String MESH = "net/minecraft/client/renderer/chunk/SectionMesh";
    private static final String SPEC = MESH + "$SectionDraw";
    private static final String SLICE = DISPATCHER + "$RenderSectionBufferSlice";
    private static final String BUFFER = "com/mojang/renderpearl/api/buffers/GpuBuffer";
    private static final String INDEX_TYPE = "com/mojang/renderpearl/api/pipeline/IndexType";
    private static final String GROUP = RENDERER + "$ChunkDrawGroup";
    private static final String CACHE = "dev/gaius/browser/BrowserChunkDrawCache";
    private static final String ENTRY = CACHE + "$Entry";
    private static final String DRAW = CACHE + "$Draw";
    private static final String REUSE = "dev/gaius/browser/BrowserChunkFrameReuse";
    private static final String FIELD = "gaius$drawDescriptors";
    private static final String EXTRACT = "extractSectionDrawGroups";
    private static final String CACHED_EXTRACT = "gaius$extractCachedSectionDrawGroups";
    private static final String EXTRACT_DESC = "(ZLjava/util/List;Ljava/util/Map;)I";
    private static final String ENTRY_DESC = "(" + ref(DISPATCHER) + ref(MESH) + ")" + ref(ENTRY);

    private ChunkDrawDescriptorPatches() { }

    static void apply(String jar, Path root, ClassNode renderer, MethodNode original) throws IOException {
        patchMesh(jar, root);
        patchAllocationMutations(jar, root);
        MethodNode cached = new MethodNode(original.access | ACC_SYNTHETIC, CACHED_EXTRACT,
                original.desc, original.signature, original.exceptions.toArray(String[]::new));
        original.accept(cached);
        renderer.methods.add(cached);
        patchLoop(cached);
        patchFrameReuse(cached);

        LabelNode baseline = new LabelNode();
        original.instructions.insert(code(call(CACHE, "enabled", "()Z"), new JumpInsnNode(IFEQ, baseline),
                load(0), new VarInsnNode(ILOAD, 1), load(2), load(3),
                new MethodInsnNode(INVOKESPECIAL, RENDERER, CACHED_EXTRACT, EXTRACT_DESC, false),
                new InsnNode(IRETURN), baseline));
        original.instructions.insertBefore(only(original, IRETURN, "baseline return", 1), code(
                load(0), new FieldInsnNode(GETFIELD, RENDERER, "visibleSections",
                        "Lit/unimi/dsi/fastutil/objects/ObjectArrayList;"),
                load(0), new FieldInsnNode(GETFIELD, RENDERER, "sectionRenderDispatcher", ref(DISPATCHER)),
                call(CACHE, "baseline", "(Ljava/util/List;" + ref(DISPATCHER) + ")V")));
        write(jar, root, renderer);
    }

    private static void patchLoop(MethodNode method) {
        int mesh = local(method, "sectionMesh", ref(MESH));
        int layerIndex = layerIncrement(method).var;
        int layer = local(method, "layer", "Lnet/minecraft/client/renderer/chunk/ChunkSectionLayer;");
        int spec = local(method, "draw", ref(SPEC));
        int slice = local(method, "slice", ref(SLICE));
        int info = local(method, "sectionInfoDataIndex", "I");
        int max = local(method, "largestIndexCount", "I");
        int hash = local(method, "combinedHash", "I");
        int vertex = local(method, "vertexBuffer", ref(BUFFER));
        int index = local(method, "indexBuffer", ref(BUFFER));
        int type = local(method, "indexType", ref(INDEX_TYPE));
        int first = local(method, "firstIndex", "I");
        int base = local(method, "baseVertex", "I");
        int group = local(method, "drawGroup", ref(GROUP));
        int entry = method.maxLocals++;
        int hit = method.maxLocals++;
        int draw = method.maxLocals++;

        var preLayer = uniqueStore(method, layer, ASTORE);
        var layersInit = uniqueCall(method, "dev/gaius/browser/BrowserChunkSectionLayers", "values");
        var hashInit = firstStore(method, hash, ISTORE);
        var baseStore = uniqueStore(method, base, ISTORE);
        var groupInit = firstStore(method, group, ASTORE);
        require(next(baseStore).getOpcode() == ACONST_NULL && next(next(baseStore)) == groupInit,
                "base vertex is no longer followed by group initialization");
        require(previous(hashInit) instanceof IntInsnNode seed && seed.getOpcode() == SIPUSH,
                "group hash seed changed shape");
        JumpInsnNode lastSkip = null;
        var customStore = next(uniqueCall(method, SPEC, "hasCustomIndexBuffer"));
        require(customStore instanceof VarInsnNode && customStore.getOpcode() == ISTORE,
                "custom-index flag no longer has a local");
        int custom = ((VarInsnNode) customStore).var;
        AbstractInsnNode infoStart = next(customStore);
        for (; infoStart != null && infoStart != previous(hashInit); infoStart = next(infoStart)) {
            if (infoStart instanceof JumpInsnNode jump && jump.getOpcode() == GOTO) lastSkip = jump;
            if (infoStart instanceof VarInsnNode v && v.getOpcode() == ILOAD && v.var == info) break;
        }
        require(lastSkip != null && next(lastSkip.label) instanceof IincInsnNode inc
                && inc.var == layerIndex && inc.incr == 1, "skip target is no longer the layer increment");
        require(infoStart instanceof VarInsnNode v && v.getOpcode() == ILOAD && v.var == info,
                "dynamic section info start changed");
        require(next(infoStart).getOpcode() == ICONST_M1, "section info sentinel changed");

        JumpInsnNode end = null;
        for (var in : method.instructions.toArray()) {
            if (in instanceof JumpInsnNode j && j.getOpcode() == IF_ICMPGE && previous(j) instanceof VarInsnNode
                    && previous(previous(j)) instanceof VarInsnNode v && v.var == layerIndex) {
                require(end == null, "multiple layer loop exits");
                end = j;
            }
        }
        require(end != null && next(end.label).getOpcode() == GOTO, "layer loop no longer exits to next section");

        method.instructions.insert(code(call(CACHE, "beginFrame", "()V")));
        method.instructions.insertBefore(only(method, IRETURN, "cached return", 0),
                call(CACHE, "endFrame", "()V"));
        method.instructions.insertBefore(layersInit, code(load(0),
                new FieldInsnNode(GETFIELD, RENDERER, "sectionRenderDispatcher", ref(DISPATCHER)),
                load(mesh), call(COMPILED, "gaius$drawEntry", ENTRY_DESC), new InsnNode(DUP),
                new VarInsnNode(ASTORE, entry), call(CACHE, "beginSection", "(" + ref(ENTRY) + ")Z"),
                new VarInsnNode(ISTORE, hit)));

        // Only the miss path reads SectionMesh + slice and computes the stable locals below.
        LabelNode miss = new LabelNode();
        LabelNode sectionInfo = new LabelNode();
        method.instructions.insertBefore(infoStart, sectionInfo);
        method.instructions.insert(preLayer, code(new VarInsnNode(ILOAD, hit), new JumpInsnNode(IFEQ, miss),
                load(entry), new VarInsnNode(ILOAD, layerIndex), virtual(ENTRY, "draw", "(I)" + ref(DRAW)),
                new VarInsnNode(ASTORE, draw), load(draw), new JumpInsnNode(IFNULL, lastSkip.label),
                load(draw), virtual(DRAW, "spec", "()" + ref(SPEC)), new VarInsnNode(ASTORE, spec),
                // Both edges of the shared info block must have the same JVM local types.
                new InsnNode(ACONST_NULL), new VarInsnNode(ASTORE, slice),
                new InsnNode(ICONST_0), new VarInsnNode(ISTORE, custom),
                new JumpInsnNode(GOTO, sectionInfo), miss));

        // Load the saved grouping fields after the shared section-info assembly.
        LabelNode compute = new LabelNode();
        LabelNode groupStart = new LabelNode();
        // The same descriptor local is initialized on the miss when entering the loop.
        method.instructions.insert(miss, code(new InsnNode(ACONST_NULL), new VarInsnNode(ASTORE, draw)));
        method.instructions.insertBefore(previous(hashInit), code(load(draw), new JumpInsnNode(IFNULL, compute),
                load(draw), virtual(DRAW, "groupHash", "()I"), new VarInsnNode(ISTORE, hash),
                load(draw), virtual(DRAW, "vertexBuffer", "()" + ref(BUFFER)), new VarInsnNode(ASTORE, vertex),
                load(draw), virtual(DRAW, "indexBuffer", "()" + ref(BUFFER)), new VarInsnNode(ASTORE, index),
                load(draw), virtual(DRAW, "indexType", "()" + ref(INDEX_TYPE)), new VarInsnNode(ASTORE, type),
                load(draw), virtual(DRAW, "firstIndex", "()I"), new VarInsnNode(ISTORE, first),
                load(draw), virtual(DRAW, "baseVertex", "()I"), new VarInsnNode(ISTORE, base),
                load(index), new JumpInsnNode(IFNONNULL, groupStart),
                new VarInsnNode(ILOAD, max), load(spec), virtual(SPEC, "indexCount", "()I"),
                call("java/lang/Math", "max", "(II)I"), new VarInsnNode(ISTORE, max),
                new JumpInsnNode(GOTO, groupStart), compute));
        method.instructions.insert(baseStore, code(load(entry), new VarInsnNode(ILOAD, layerIndex),
                load(spec), new VarInsnNode(ILOAD, hash), load(vertex), load(index), load(type),
                new VarInsnNode(ILOAD, first), new VarInsnNode(ILOAD, base),
                call(CACHE, "remember", "(" + ref(ENTRY) + "I" + ref(SPEC) + "I" + ref(BUFFER)
                        + ref(BUFFER) + ref(INDEX_TYPE) + "II)V"), groupStart));
        method.instructions.insertBefore(next(end.label), code(load(entry),
                call(CACHE, "endSection", "(" + ref(ENTRY) + ")V")));
    }

    /**
     * {@code ?cpuesdg=1}: whole-frame replay in the cached copy only. The original method (and so the
     * default build) is not touched; with {@code ?chunkcache=1} alone both hooks fall through after one
     * static flag test.
     */
    private static void patchFrameReuse(MethodNode method) {
        String list = "Lit/unimi/dsi/fastutil/objects/ObjectArrayList;";
        FieldInsnNode options = uniqueField(method, RENDERER, "optionsRenderState");
        FieldInsnNode fade = uniqueField(method, null, "chunkSectionFadeInTime");
        FieldInsnNode world = uniqueField(method, RENDERER, "levelRenderState");
        require(next(options) == fade && fade.desc.equals("D"), "fade-in option read changed shape");
        AbstractInsnNode ret = only(method, IRETURN, "cached return", 0);
        String args = list + ref(DISPATCHER) + "ZDLjava/util/List;Ljava/util/Map;";

        LabelNode full = new LabelNode();
        LabelNode replayed = new LabelNode();
        LabelNode pop = new LabelNode();
        InsnList prelude = code(call(CACHE, "frameReuse", "()Z"), new JumpInsnNode(IFEQ, full));
        prelude.add(reuseArgs(list, options, fade));
        prelude.add(code(load(0), new FieldInsnNode(GETFIELD, RENDERER, world.name, world.desc),
                call(REUSE, "replay", "(" + args + "Ljava/lang/Object;)I"),
                new InsnNode(DUP), new JumpInsnNode(IFLT, pop), replayed, new InsnNode(IRETURN),
                pop, new InsnNode(POP), full));
        method.instructions.insert(prelude);

        LabelNode skip = new LabelNode();
        InsnList record = code(call(CACHE, "frameReuse", "()Z"), new JumpInsnNode(IFEQ, skip), new InsnNode(DUP));
        record.add(reuseArgs(list, options, fade));
        record.add(code(call(REUSE, "record", "(I" + args + ")V"), skip));
        method.instructions.insertBefore(ret, record);
    }

    private static InsnList reuseArgs(String list, FieldInsnNode options, FieldInsnNode fade) {
        return code(load(0), new FieldInsnNode(GETFIELD, RENDERER, "visibleSections", list),
                load(0), new FieldInsnNode(GETFIELD, RENDERER, "sectionRenderDispatcher", ref(DISPATCHER)),
                new VarInsnNode(ILOAD, 1),
                load(0), new FieldInsnNode(GETFIELD, RENDERER, options.name, options.desc),
                new FieldInsnNode(GETFIELD, fade.owner, fade.name, fade.desc),
                load(2), load(3));
    }

    private static FieldInsnNode uniqueField(MethodNode m, String owner, String name) {
        FieldInsnNode result = null;
        for (var in : m.instructions.toArray()) {
            if (in instanceof FieldInsnNode f && f.getOpcode() == GETFIELD && f.name.equals(name)
                    && (owner == null || f.owner.equals(owner))) {
                require(result == null, "multiple " + name + " reads");
                result = f;
            }
        }
        require(result != null, "missing " + name + " read");
        return result;
    }

    private static void patchMesh(String jar, Path root) throws IOException {
        ClassNode mesh = TerrainBatchPatches.readCurrent(jar, root, COMPILED);
        mesh.fields.add(new FieldNode(ACC_PRIVATE | ACC_SYNTHETIC, FIELD, ref(ENTRY), null, null));
        var entry = new MethodNode(ACC_PUBLIC | ACC_STATIC | ACC_SYNTHETIC,
                "gaius$drawEntry", ENTRY_DESC, null, null);
        LabelNode compiled = new LabelNode();
        LabelNode absent = new LabelNode();
        entry.instructions.add(code(call(CACHE, "enabled", "()Z"), new JumpInsnNode(IFEQ, absent),
                load(1), new TypeInsnNode(INSTANCEOF, COMPILED), new JumpInsnNode(IFNE, compiled),
                absent, new InsnNode(ACONST_NULL), new InsnNode(ARETURN), compiled,
                load(1), new TypeInsnNode(CHECKCAST, COMPILED), new InsnNode(DUP),
                new FieldInsnNode(GETFIELD, COMPILED, FIELD, ref(ENTRY)), load(0),
                call(CACHE, "entry", "(" + ref(ENTRY) + ref(DISPATCHER) + ")" + ref(ENTRY)),
                new InsnNode(DUP_X1), new FieldInsnNode(PUTFIELD, COMPILED, FIELD, ref(ENTRY)),
                new InsnNode(ARETURN)));
        mesh.methods.add(entry);
        var invalidate = new MethodNode(ACC_PUBLIC | ACC_STATIC | ACC_SYNTHETIC,
                "gaius$invalidateDrawEntry", "(Ljava/lang/Object;)V", null, null);
        LabelNode done = new LabelNode();
        invalidate.instructions.add(code(load(0), new TypeInsnNode(INSTANCEOF, COMPILED),
                new JumpInsnNode(IFEQ, done), load(0), new TypeInsnNode(CHECKCAST, COMPILED),
                new InsnNode(ACONST_NULL), new FieldInsnNode(PUTFIELD, COMPILED, FIELD, ref(ENTRY)),
                done, new InsnNode(RETURN)));
        mesh.methods.add(invalidate);
        write(jar, root, mesh);
    }

    private static void patchAllocationMutations(String jar, Path root) throws IOException {
        String owner = RenderpearlTerrainPatches.UBER_GPU_BUFFER;
        ClassNode buffer = TerrainBatchPatches.readCurrent(jar, root, owner);
        List<String> mutations = new ArrayList<>();
        for (MethodNode method : buffer.methods) {
            for (var in : method.instructions.toArray()) {
                if (!(in instanceof FieldInsnNode f) || f.getOpcode() != GETFIELD || !f.owner.equals(owner)
                        || !f.name.equals("allocationMap")) continue;
                MethodInsnNode mutation = SectionSliceCachePatches.consumer(f, method.name);
                var invalidate = call(COMPILED, "gaius$invalidateDrawEntry", "(Ljava/lang/Object;)V");
                switch (mutation.name + mutation.desc) {
                    case "put(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" ->
                            method.instructions.insertBefore(mutation, whenEnabled(new InsnNode(SWAP), new InsnNode(DUP),
                                    invalidate, new InsnNode(SWAP)));
                    case "remove(Ljava/lang/Object;)Ljava/lang/Object;" ->
                            method.instructions.insertBefore(mutation, whenEnabled(new InsnNode(DUP), invalidate));
                    case "clear()V" -> method.instructions.insert(mutation, whenEnabled(call(CACHE, "clear", "()V")));
                    case "get(Ljava/lang/Object;)Ljava/lang/Object;" -> { continue; }
                    default -> throw new IllegalStateException("Unknown allocationMap consumer " + mutation.name);
                }
                mutations.add(mutation.name);
            }
        }
        require(mutations.size() == 3 && mutations.containsAll(List.of("put", "remove", "clear")),
                "expected exact allocationMap mutations, got " + mutations);
        write(jar, root, buffer);
    }

    // Leave the original operands untouched on the OFF edge, including both Map.put arguments.
    private static InsnList whenEnabled(AbstractInsnNode... hook) {
        LabelNode off = new LabelNode();
        InsnList instructions = code(call(CACHE, "enabled", "()Z"), new JumpInsnNode(IFEQ, off));
        instructions.add(code(hook));
        instructions.add(off);
        return instructions;
    }

    private static int local(MethodNode m, String name, String desc) {
        var matches = m.localVariables.stream().filter(l -> l.name.equals(name) && l.desc.equals(desc)).toList();
        require(matches.stream().map(l -> l.index).distinct().count() == 1, "local shape changed: " + name);
        return matches.getFirst().index;
    }

    private static IincInsnNode layerIncrement(MethodNode m) {
        var matches = new ArrayList<IincInsnNode>();
        for (var in : m.instructions.toArray()) if (in instanceof IincInsnNode i) matches.add(i);
        require(matches.size() == 1, "layer loop increment changed");
        return matches.getFirst();
    }

    private static AbstractInsnNode uniqueStore(MethodNode m, int local, int opcode) {
        var first = firstStore(m, local, opcode);
        for (var in = next(first); in != null; in = next(in)) {
            require(!(in instanceof VarInsnNode v) || v.getOpcode() != opcode || v.var != local,
                    "multiple writes to local " + local);
        }
        return first;
    }

    private static AbstractInsnNode firstStore(MethodNode m, int local, int opcode) {
        for (var in : m.instructions.toArray()) {
            if (in instanceof VarInsnNode v && v.getOpcode() == opcode && v.var == local) return v;
        }
        throw new IllegalStateException("Missing store for local " + local);
    }

    private static MethodInsnNode uniqueCall(MethodNode m, String owner, String name) {
        MethodInsnNode result = null;
        for (var in : m.instructions.toArray()) {
            if (in instanceof MethodInsnNode call && call.owner.equals(owner) && call.name.equals(name)) {
                require(result == null, "multiple " + name + " calls");
                result = call;
            }
        }
        require(result != null, "missing " + name + " call");
        return result;
    }

    private static AbstractInsnNode only(MethodNode m, int opcode, String why, int skip) {
        AbstractInsnNode result = null;
        for (var in : m.instructions.toArray()) {
            if (in.getOpcode() != opcode) continue;
            if (skip > 0) { skip--; continue; }
            require(result == null, "multiple " + why + " instructions");
            result = in;
        }
        require(result != null, "missing " + why + " instruction");
        return result;
    }

    private static AbstractInsnNode next(AbstractInsnNode in) {
        do { in = in.getNext(); } while (in != null && in.getOpcode() < 0);
        return in;
    }

    private static AbstractInsnNode previous(AbstractInsnNode in) {
        do { in = in.getPrevious(); } while (in != null && in.getOpcode() < 0);
        return in;
    }

    private static void require(boolean ok, String reason) {
        if (!ok) throw new IllegalStateException("26.3 draw descriptor patch: " + reason);
    }

    private static String ref(String owner) { return "L" + owner + ";"; }
    private static VarInsnNode load(int local) { return new VarInsnNode(ALOAD, local); }
    private static MethodInsnNode call(String owner, String name, String desc) {
        return new MethodInsnNode(INVOKESTATIC, owner, name, desc, false);
    }
    private static MethodInsnNode virtual(String owner, String name, String desc) {
        return new MethodInsnNode(INVOKEVIRTUAL, owner, name, desc, false);
    }
    private static InsnList code(AbstractInsnNode... nodes) {
        var list = new InsnList();
        for (var node : nodes) list.add(node);
        return list;
    }

    private static void write(String jar, Path root, ClassNode node) throws IOException {
        Path file = root.resolve(node.name + ".class");
        try (var writer = HierarchyClassWriter.create(HierarchyClassWriter.source(node, jar), file)) {
            node.accept(writer);
            Files.createDirectories(file.getParent());
            Files.write(file, writer.toByteArray());
        }
    }
}
