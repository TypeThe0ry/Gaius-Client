// SPDX-FileCopyrightText: 2026 TypeTheory (Gaius original)
// SPDX-License-Identifier: MIT

package dev.gaius.tools.patches.render;

import static dev.gaius.tools.patches.support.ClientPatchSupport.find;
import static dev.gaius.tools.patches.support.ClientPatchSupport.nextOpcode;
import static dev.gaius.tools.patches.support.ClientPatchSupport.read;
import static dev.gaius.tools.patches.support.ClientPatchSupport.writeComputeFrames;

import java.io.IOException;
import java.nio.file.Path;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.*;

/** 26.3 Wasm client allocation hooks. Vanilla retains ownership of handles and slices. */
final class BrowserGpuPoolPatches implements Opcodes {
    private static final String POLICY = "dev/gaius/browser/render/BrowserGpuPoolPolicy";
    private static final String WINDOW = "dev/gaius/gpu/webgpu/GpuPoolSizing$UniformWindow";
    private static final String WINDOW_FIELD = "gaius$uniformWindow";
    private static final String WINDOW_DESC = "L" + WINDOW + ";";

    private BrowserGpuPoolPatches() {}

    static void patchVertexHeap(ClassNode node, String uploadDescriptor) {
        MethodNode upload = find(node, "uploadStagedAllocations", uploadDescriptor);
        FieldInsnNode size = null;
        int count = 0;
        for (AbstractInsnNode insn : upload.instructions.toArray()) {
            if (insn instanceof FieldInsnNode field && field.getOpcode() == GETFIELD
                    && field.owner.equals(node.name) && field.name.equals("heapSize")
                    && field.desc.equals("I")) {
                count++;
                size = field; // The first read is the vanilla assertion; the second sizes a new heap.
            }
        }
        if (count != 2 || nextOpcode(size).getOpcode() != I2L
                || !(nextOpcode(nextOpcode(size)) instanceof VarInsnNode load)
                || load.getOpcode() != ALOAD || load.var != 1) {
            throw new IllegalStateException("Unexpected UberGpuBuffer heap constructor size site");
        }
        InsnList choice = new InsnList();
        choice.add(new VarInsnNode(LLOAD, 8)); // The same request passed to TLSF.allocate below.
        choice.add(field(node.name, "alignSize", "I"));
        choice.add(field(node.name, "nodes", "Ljava/util/List;"));
        choice.add(new MethodInsnNode(INVOKEINTERFACE, "java/util/List", "size", "()I", true));
        choice.add(new MethodInsnNode(INVOKESTATIC, POLICY, "vertexHeap", "(IJII)J", false));
        AbstractInsnNode widen = nextOpcode(size);
        upload.instructions.insert(size, choice);
        upload.instructions.remove(widen);
    }

    static void patchUniforms(String jar, Path output) throws IOException {
        for (String name : new String[]{"DynamicGpuDataStorageMapped", "DynamicGpuDataStorageNonMapped"}) {
            String entry = "net/minecraft/client/renderer/" + name + ".class";
            ClassNode owner = read(jar, entry);
            patchUniform(owner);
            writeComputeFrames(owner, output.resolve(name + ".class"));
        }
    }

    private static void patchUniform(ClassNode owner) {
        String c = owner.name;
        MethodNode ctor = find(owner, "<init>", "(Ljava/lang/String;III)V");
        AbstractInsnNode ctorReturn = unique(ctor, RETURN);
        owner.fields.add(new FieldNode(ACC_PRIVATE | ACC_FINAL | ACC_SYNTHETIC,
                WINDOW_FIELD, WINDOW_DESC, null, null));
        InsnList init = new InsnList();
        init.add(new VarInsnNode(ALOAD, 0));
        init.add(new TypeInsnNode(NEW, WINDOW));
        init.add(new InsnNode(DUP));
        init.add(new VarInsnNode(ALOAD, 1));
        init.add(new VarInsnNode(ILOAD, 4));
        init.add(new MethodInsnNode(INVOKESTATIC, POLICY, "uniformFloor", "(Ljava/lang/String;I)I", false));
        init.add(new MethodInsnNode(INVOKESPECIAL, WINDOW, "<init>", "(I)V", false));
        init.add(new FieldInsnNode(PUTFIELD, c, WINDOW_FIELD, WINDOW_DESC));
        ctor.instructions.insertBefore(ctorReturn, init);

        MethodNode resize = find(owner, "resizeBuffers", "(I)V");
        LabelNode skipGrowth = new LabelNode();
        InsnList growth = new InsnList();
        growth.add(new VarInsnNode(ILOAD, 1));
        growth.add(field(c, "capacity", "I"));
        growth.add(new JumpInsnNode(IF_ICMPLE, skipGrowth));
        growth.add(field(c, WINDOW_FIELD, WINDOW_DESC));
        growth.add(field(c, "nextBlock", "I"));
        growth.add(new MethodInsnNode(INVOKEVIRTUAL, WINDOW, "grew", "(I)V", false));
        growth.add(skipGrowth);
        resize.instructions.insert(growth);

        MethodNode end = find(owner, "endFrame", "()V");
        AbstractInsnNode endReturn = unique(end, RETURN);
        AbstractInsnNode reset = end.instructions.getFirst();
        while (reset != null && reset.getOpcode() < 0) reset = reset.getNext();
        if (!(reset instanceof VarInsnNode receiver) || receiver.getOpcode() != ALOAD || receiver.var != 0
                || nextOpcode(reset).getOpcode() != ICONST_0
                || !(nextOpcode(nextOpcode(reset)) instanceof FieldInsnNode f)
                || f.getOpcode() != PUTFIELD || !f.owner.equals(c) || !f.name.equals("nextBlock")) {
            throw new IllegalStateException(c + ".endFrame no longer starts with a nextBlock reset");
        }
        int target = end.maxLocals++;
        InsnList sample = new InsnList();
        sample.add(field(c, WINDOW_FIELD, WINDOW_DESC));
        sample.add(field(c, "label", "Ljava/lang/String;"));
        sample.add(field(c, "usage", "I"));
        sample.add(field(c, "nextBlock", "I"));
        sample.add(field(c, "capacity", "I"));
        sample.add(field(c, "blockSize", "I"));
        sample.add(new MethodInsnNode(INVOKESTATIC, POLICY, "endUniformFrame",
                "(" + WINDOW_DESC + "Ljava/lang/String;IIII)I", false));
        sample.add(new VarInsnNode(ISTORE, target));
        end.instructions.insertBefore(reset, sample);

        LabelNode finish = new LabelNode();
        InsnList shrink = new InsnList();
        shrink.add(new VarInsnNode(ILOAD, target));
        shrink.add(field(c, "capacity", "I"));
        shrink.add(new JumpInsnNode(IF_ICMPGE, finish));
        shrink.add(new VarInsnNode(ALOAD, 0));
        shrink.add(new VarInsnNode(ILOAD, target));
        shrink.add(new MethodInsnNode(INVOKEVIRTUAL, c, "resizeBuffers", "(I)V", false));
        shrink.add(finish);
        // Old buffers are queued after the normal sweep and are closed on the following sweep.
        end.instructions.insertBefore(endReturn, shrink);
    }

    private static InsnList field(String owner, String name, String desc) {
        InsnList list = new InsnList();
        list.add(new VarInsnNode(ALOAD, 0));
        list.add(new FieldInsnNode(GETFIELD, owner, name, desc));
        return list;
    }

    private static AbstractInsnNode unique(MethodNode method, int opcode) {
        AbstractInsnNode site = null;
        for (AbstractInsnNode insn : method.instructions.toArray()) {
            if (insn.getOpcode() != opcode) continue;
            if (site != null) throw new IllegalStateException(method.name + " has multiple return sites");
            site = insn;
        }
        if (site == null) throw new IllegalStateException(method.name + " is missing its return site");
        return site;
    }
}
