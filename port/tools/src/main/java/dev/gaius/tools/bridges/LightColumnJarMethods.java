package dev.gaius.tools.bridges;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.jar.JarFile;
import org.objectweb.asm.Label;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.IincInsnNode;
import org.objectweb.asm.tree.JumpInsnNode;
import org.objectweb.asm.tree.LabelNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.TypeInsnNode;
import org.objectweb.asm.tree.VarInsnNode;

/** Extracts and specializes vanilla lighting operations for the Gaius column ABI. */
final class LightColumnJarMethods implements Opcodes {
    private static final String PACKAGE = "net/minecraft/world/level/lighting/";
    private static final String SKY = PACKAGE + "SkyLightEngine";
    private static final String BLOCK = PACKAGE + "BlockLightEngine";
    private static final String LIGHT = PACKAGE + "LightEngine";
    private static final String SKY_STORAGE = PACKAGE + "SkyLightSectionStorage";
    private static final String BLOCK_STORAGE = PACKAGE + "BlockLightSectionStorage";
    private static final String LAYER_STORAGE = PACKAGE + "LayerLightSectionStorage";
    private static final String BLOCK_POS = "net/minecraft/core/BlockPos";
    private static final String SECTION_POS = "net/minecraft/core/SectionPos";
    private static final String QUEUE = LIGHT + "$QueueEntry";
    private static final String DIRECTION = "net/minecraft/core/Direction";
    private static final String STATE = "net/minecraft/world/level/block/state/BlockState";
    private static final String EMPTY_SECTIONS = "propagateFromEmptySections";
    private static final String EMPTY_SECTIONS_DESC = "(JL" + DIRECTION + ";IZI)V";

    final Code emptySections;
    final Code blockDecrease;
    final Code skyDecrease;
    final Code fallback;
    final Code increase;
    final Code increaseQueueGuard;
    final Code storingSection;
    final Code storedLevel;
    final Code hasStoredLight;
    final Code decreaseThreshold;
    final Code emissionRead;
    final Code emissionEnabled;
    final Code skyIncreaseBelow;
    final Code skyDecreaseBelow;
    final MethodInsnNode increaseQueue;
    final MethodInsnNode toSection;
    final MethodInsnNode getOpposite;
    final MethodInsnNode getState;

    LightColumnJarMethods(JarFile jar) throws IOException {
        var sky = UnihexJarMethods.read(jar, SKY);
        var block = UnihexJarMethods.read(jar, BLOCK);
        emptySections = new Code(code(transformSky(method(sky, EMPTY_SECTIONS, EMPTY_SECTIONS_DESC))), Map.of());
        var skyUp = method(sky, "propagateIncrease", "(JJI)V");
        var blockUp = method(block, "propagateIncrease", "(JJI)V");
        var skyDown = method(sky, "propagateDecrease", "(JJ)V");
        var blockDown = method(block, "propagateDecrease", "(JJ)V");
        var skyStore = storageWrite(skyUp, SKY_STORAGE);
        var blockStore = storageWrite(blockUp, BLOCK_STORAGE);
        increase = increaseWrite(skyStore);
        requireSameStraightLine(increase, increaseWrite(blockStore));
        var queueTest = nextExecutable(skyStore.getLast());
        var skipQueue = requireJump(nextExecutable(nextExecutable(queueTest)), IF_ICMPLE);
        var enqueue = uniqueCall(skyUp, SKY, "enqueueIncrease");
        check(indexOf(skipQueue.label) == indexOf(enqueue) + 1, "increase continuation target");
        increaseQueueGuard = specialize(slice(skyUp, queueTest, skipQueue),
                Map.of(local(queueTest, ILOAD), 5), Map.of(skipQueue.label, 3));
        increaseQueue = retarget(enqueue);
        check(shape(increaseQueue).equals(shape(retarget(uniqueCall(blockUp, BLOCK, "enqueueIncrease")))),
                "shared increase queue ABI");

        // Bind vanilla's loop locals to the bridge's explicit destination and level inputs.
        var skyClear = storageWrite(skyDown, SKY_STORAGE);
        var skySkip = uniqueCall(skyDown, QUEUE, "decreaseSkipOneDirection");
        var skyBack = oppositeBefore(skySkip);
        var skyPos = local(skyClear.get(3), LLOAD);
        var skyStored = localBefore(previousExecutable(skyBack), ILOAD);
        var skyDirection = localBefore(skyBack, ALOAD);
        var skyLocals = Map.of(0, 0, skyPos, 2, skyStored, 10, skyDirection, 12);
        getOpposite = skyBack;
        skyDecrease = specialize(slice(skyDown, skyClear.getFirst(), nextExecutable(skySkip)),
                skyLocals, skyBack);
        var skyFallback = uniqueCall(skyDown, QUEUE, "increaseOnlyOneDirection");
        var fallbackStart = code(skyDown).get(indexOf(skyFallback) - 6);
        fallback = specialize(slice(skyDown, fallbackStart,
                nextExecutable(skyFallback)), skyLocals, oppositeBefore(skyFallback));
        var stored = uniqueCall(skyDown, SKY_STORAGE, "getStoredLevel");
        var storeLocal = nextExecutable(stored);
        storedLevel = specialize(slice(skyDown, code(skyDown).get(indexOf(stored) - 4), storeLocal),
                Map.of(0, 0, skyPos, 2, skyStored, 10));
        var testStored = nextExecutable(storeLocal);
        var nonzero = requireJump(nextExecutable(testStored), IFNE);
        var thresholdStart = nextExecutable(nonzero.label);
        hasStoredLight = specialize(slice(skyDown, testStored, nonzero), Map.of(skyStored, 10),
                Map.of(nonzero.label, 2));
        var magnitude = local(nextExecutable(thresholdStart), ILOAD);
        var threshold = requireJump(previousExecutable(skyClear.getFirst()), IF_ICMPGT);
        check(indexOf(threshold.label) == indexOf(fallbackStart), "decrease fallback target");
        decreaseThreshold = specialize(slice(skyDown, thresholdStart, threshold),
                Map.of(skyStored, 10, magnitude, 5), Map.of(threshold.label, 5));
        toSection = uniqueCall(skyDown, SECTION_POS, "blockToSection");
        var storing = uniqueCall(skyDown, SKY_STORAGE, "storingLightForSection");
        storingSection = specialize(slice(skyDown, code(skyDown).get(indexOf(storing) - 5), storing),
                Map.of(0, 0, skyPos, 8), toSection);

        // Specialize the block clear/requeue tail to the precomputed reverse direction.
        var blockClear = storageWrite(blockDown, BLOCK_STORAGE);
        var blockSkip = uniqueCall(blockDown, QUEUE, "decreaseSkipOneDirection");
        var blockBack = oppositeBefore(blockSkip);
        var blockEmission = uniqueCall(blockDown, BLOCK, "getEmission");
        var blockState = uniqueCall(blockDown, BLOCK, "getState");
        var fromEmission = uniqueCall(blockDown, QUEUE, "increaseLightFromEmission");
        blockDecrease = specialize(slice(blockDown, blockClear.getFirst(), nextExecutable(fromEmission)),
                Map.of(0, 0, local(blockClear.get(3), LLOAD), 2,
                        localBefore(previousExecutable(blockBack), ILOAD), 10, localBefore(blockBack, ALOAD), 12,
                        localAfter(blockState, ASTORE), 13, localAfter(blockEmission, ISTORE), 14), blockBack);
        getState = retarget(blockState);

        var emission = method(block, "getEmission", "(JL" + STATE + ";)I");
        var getEmission = uniqueCall(emission, STATE, "getLightEmission");
        var lightOn = uniqueCall(emission, BLOCK_STORAGE, "lightOnInSection");
        var section = uniqueCall(emission, SECTION_POS, "blockToSection");
        emissionRead = specialize(slice(emission, previousExecutable(getEmission), nextExecutable(getEmission)),
                Map.of(localBefore(getEmission, ALOAD), 13, localAfter(getEmission, ISTORE), 14));
        // The caller already computed the section key. Reuse it and keep the donor's storage test.
        emissionEnabled = specialize(slice(emission, code(emission).get(indexOf(lightOn) - 5), lightOn),
                Map.of(0, 0, localBefore(section, LLOAD), 8), section);
        skyIncreaseBelow = below(skyUp, 5);
        skyDecreaseBelow = below(skyDown, 10);
    }

    private static Code below(MethodNode method, int level) {
        var call = uniqueCall(method, SKY, EMPTY_SECTIONS);
        var args = slice(method, code(method).get(indexOf(call) - 6), previousExecutable(call));
        var bindings = Map.of(0, 0, local(args.get(1), LLOAD), 2, local(args.get(2), ALOAD), 4,
                local(args.get(3), ILOAD), level, local(args.get(5), ILOAD), 7);
        // Lift the original receiver and redirect to the generated static helper.
        var code = specialize(args, bindings);
        var result = new ArrayList<>(code.instructions());
        result.add(new MethodInsnNode(INVOKESTATIC, PACKAGE + "GaiusLightColumnAccess", call.name,
                "(L" + LIGHT + ";" + call.desc.substring(1), false));
        return new Code(result, Map.of());
    }

    private static Code increaseWrite(List<AbstractInsnNode> write) {
        return specialize(write, Map.of(0, 0, local(write.get(3), LLOAD), 2, local(write.get(4), ILOAD), 5));
    }

    private static List<?> shape(AbstractInsnNode instruction) {
        int opcode = instruction.getOpcode();
        return switch (instruction) {
            case VarInsnNode v -> List.of(opcode, v.var);
            case FieldInsnNode f -> List.of(opcode, f.owner, f.name, f.desc);
            case MethodInsnNode m -> List.of(opcode, m.owner, m.name, m.desc, m.itf);
            default -> throw new IllegalArgumentException("Unexpected instruction in shared lighting ABI: " + opcode);
        };
    }

    private static void requireSameStraightLine(Code sky, Code block) {
        check(sky.instructions().stream().map(LightColumnJarMethods::shape).toList().equals(
                block.instructions().stream().map(LightColumnJarMethods::shape).toList()),
                "shared sky and block write ABI");
    }

    private static List<AbstractInsnNode> storageWrite(MethodNode method, String owner) {
        var call = uniqueCall(method, owner, "setStoredLevel");
        var write = slice(method, code(method).get(indexOf(call) - 5), call);
        check(write.get(1) instanceof FieldInsnNode field && field.name.equals("storage")
                && write.get(2) instanceof TypeInsnNode cast && cast.getOpcode() == CHECKCAST
                && cast.desc.equals(owner), method.name + " storage receiver");
        return write;
    }

    private static MethodInsnNode oppositeBefore(AbstractInsnNode call) {
        var previous = previousExecutable(call);
        check(previous instanceof MethodInsnNode m && m.owner.equals(DIRECTION) && m.name.equals("getOpposite"),
                "expected donor opposite direction");
        return (MethodInsnNode) previous;
    }

    private static int local(AbstractInsnNode insn, int opcode) {
        check(insn instanceof VarInsnNode && insn.getOpcode() == opcode, "expected local operand " + opcode);
        return ((VarInsnNode) insn).var;
    }

    private static JumpInsnNode requireJump(AbstractInsnNode insn, int opcode) {
        check(insn instanceof JumpInsnNode && insn.getOpcode() == opcode, "expected lighting branch " + opcode);
        return (JumpInsnNode) insn;
    }

    private static int localBefore(AbstractInsnNode insn, int opcode) {
        return local(previousExecutable(insn), opcode);
    }

    private static int localAfter(AbstractInsnNode insn, int opcode) {
        return local(nextExecutable(insn), opcode);
    }

    private static AbstractInsnNode previousExecutable(AbstractInsnNode from) {
        for (var n = from.getPrevious(); n != null; n = n.getPrevious()) if (n.getOpcode() >= 0) return n;
        throw new IllegalArgumentException("Missing lighting instruction predecessor");
    }

    private static List<AbstractInsnNode> slice(MethodNode method, AbstractInsnNode start, AbstractInsnNode end) {
        return code(method).subList(indexOf(start), indexOf(end) + 1);
    }

    private static MethodInsnNode retarget(MethodInsnNode call) {
        String owner = switch (call.owner) {
            case SKY, BLOCK -> LIGHT;
            case SKY_STORAGE, BLOCK_STORAGE -> LAYER_STORAGE;
            default -> call.owner;
        };
        return new MethodInsnNode(call.getOpcode(), owner, call.name, call.desc, call.itf);
    }

    private static Code specialize(List<AbstractInsnNode> from, Map<Integer, Integer> locals,
                                   AbstractInsnNode... omitted) {
        return specialize(from, locals, Map.of(), omitted);
    }

    private static Code specialize(List<AbstractInsnNode> from, Map<Integer, Integer> locals,
                                   Map<LabelNode, Integer> continuations, AbstractInsnNode... omitted) {
        var to = new ArrayList<AbstractInsnNode>();
        var targets = new HashMap<LabelNode, Integer>();
        var offsets = new HashMap<Integer, Integer>();
        for (var i : from) {
            offsets.put(indexOf(i), to.size());
            if (Arrays.asList(omitted).contains(i) || i instanceof TypeInsnNode cast && cast.getOpcode() == CHECKCAST
                    && (cast.desc.equals(SKY_STORAGE) || cast.desc.equals(BLOCK_STORAGE))) continue;
            to.add(switch (i) {
                case VarInsnNode v -> {
                    check(locals.containsKey(v.var), "unbound boundary local " + v.var);
                    yield new VarInsnNode(v.getOpcode(), locals.get(v.var));
                }
                case MethodInsnNode m -> retarget(m);
                case FieldInsnNode f -> new FieldInsnNode(f.getOpcode(),
                        f.owner.equals(SKY) || f.owner.equals(BLOCK) ? LIGHT : f.owner, f.name, f.desc);
                default -> i;
            });
        }
        offsets.put(indexOf(from.getLast()) + 1, to.size());
        for (var i : to) if (i instanceof JumpInsnNode j) {
            Integer offset = continuations.getOrDefault(j.label, offsets.get(indexOf(j.label)));
            check(offset != null, "branch leaves donor fragment");
            targets.put(j.label, offset);
        }
        return new Code(to, targets);
    }

    record Code(List<AbstractInsnNode> instructions, Map<LabelNode, Integer> branchTargets) {
        Code {
            instructions = List.copyOf(instructions);
            branchTargets = Map.copyOf(branchTargets);
        }

        void emit(MethodVisitor output, int from, int to, Map<Integer, Label> labels) {
            for (var insn : instructions.subList(from, to)) {
                if (insn instanceof JumpInsnNode jump) {
                    int offset = branchTargets.getOrDefault(jump.label, indexOf(jump.label));
                    var label = labels.get(offset);
                    check(label != null, "branch has no bridge label at " + offset);
                    output.visitJumpInsn(jump.getOpcode(), label);
                } else {
                    insn.accept(output);
                }
            }
        }

        void emit(MethodVisitor output, int size) {
            emit(output, size, Map.of());
        }

        void emit(MethodVisitor output, int size, Map<Integer, Label> labels) {
            expectSize(size);
            emit(output, 0, size, labels);
        }

        void expectSize(int size) {
            check(instructions.size() == size, "fragment size " + instructions.size() + " != " + size);
        }
    }

    private static MethodNode method(ClassNode cls, String name, String desc) {
        var matches = cls.methods.stream().filter(m -> m.name.equals(name) && m.desc.equals(desc)).toList();
        check(matches.size() == 1 && matches.getFirst().tryCatchBlocks.isEmpty(), cls.name + "." + name + desc);
        return matches.getFirst();
    }

    private static List<AbstractInsnNode> code(MethodNode m) {
        return Arrays.stream(m.instructions.toArray()).filter(i -> i.getOpcode() >= 0).toList();
    }

    private static void check(boolean ok, String msg) {
        if (!ok) throw new IllegalArgumentException("Unsupported local lighting method shape: " + msg);
    }

    private static MethodInsnNode uniqueCall(MethodNode m, String owner, String name) {
        var found = code(m).stream().filter(MethodInsnNode.class::isInstance).map(MethodInsnNode.class::cast)
                .filter(i -> i.owner.equals(owner) && i.name.equals(name)).toList();
        check(found.size() == 1, m.name + ": expected one call to " + owner + "." + name);
        return found.getFirst();
    }

    private static int indexOf(AbstractInsnNode node) {
        int index = 0;
        for (var prev = node.getPrevious(); prev != null; prev = prev.getPrevious()) {
            if (prev.getOpcode() >= 0) index++;
        }
        return index;
    }

    private static int previousOpcodeIndex(AbstractInsnNode node) {
        return indexOf(node) - 1;
    }

    private static AbstractInsnNode nextExecutable(AbstractInsnNode from) {
        for (var n = from.getNext(); n != null; n = n.getNext()) if (n.getOpcode() >= 0) return n;
        throw new IllegalStateException("missing successor");
    }

    private static void removeGuard(MethodNode m, AbstractInsnNode begin, JumpInsnNode jump) {
        var failure = nextExecutable(jump);
        check(jump.getOpcode() == IFNE && failure.getOpcode() == RETURN
                && indexOf(jump.label) == indexOf(failure) + 1, "expected guard with immediate return");
        for (var n = begin; n != jump.label; ) {
            var next = n.getNext();
            if (n.getOpcode() >= 0) m.instructions.remove(n);
            n = next;
        }
    }

    private static void specializeInput(MethodNode m) {
        // Specialize to one supplied neighbour across an edge with nonzero empty-section count.
        var code = code(m);
        check(code.getFirst() instanceof VarInsnNode v && v.getOpcode() == ILOAD
                && v.var == Type.getArgumentsAndReturnSizes(m.desc) / 4 - 1, "count argument guard");
        removeGuard(m, code.getFirst(), (JumpInsnNode) code.get(1));
        var edge = uniqueCall(m, SKY, "crossedSectionEdge");
        code = code(m);
        // Static predicate takes direction and two section-relative integer coordinates.
        int i = code.indexOf(edge);
        check(Type.getArgumentTypes(edge.desc).length == 3 && code.get(i - 5).getOpcode() == ALOAD
                && code.get(i - 3) instanceof MethodInsnNode a && a.owner.equals(SECTION_POS)
                && code.get(i - 1) instanceof MethodInsnNode b && b.owner.equals(SECTION_POS), "edge predicate input");
        removeGuard(m, code.get(i - 5), (JumpInsnNode) nextExecutable(edge));
        for (var insn : code(m)) {
            if (insn instanceof FieldInsnNode f && f.owner.equals(SKY)) f.owner = LIGHT;
            if (insn instanceof MethodInsnNode call && call.owner.equals(SKY)) call.owner = LIGHT;
            if (insn instanceof MethodInsnNode call && call.owner.equals(SKY_STORAGE)) call.owner = LAYER_STORAGE;
            if (insn instanceof TypeInsnNode t && t.getOpcode() == CHECKCAST && t.desc.equals(SKY_STORAGE)) {
                m.instructions.remove(insn);
            }
        }
    }

    private static void inlineCoordinate(MethodNode m) {
        // Sink a single-use coordinate extraction to its section conversion and close the local slot.
        var y = uniqueCall(m, BLOCK_POS, "getY");
        var c = code(m);
        var position = (VarInsnNode) c.get(previousOpcodeIndex(y));
        var store = (VarInsnNode) nextExecutable(y);
        check(position.getOpcode() == LLOAD && store.getOpcode() == ISTORE, "Y extraction shape");
        var uses = c.stream().filter(i -> i instanceof VarInsnNode v && v.var == store.var).toList();
        check(uses.size() == 2 && uses.getLast().getOpcode() == ILOAD
                && nextExecutable(uses.getLast()) instanceof MethodInsnNode call
                && call.owner.equals(SECTION_POS) && call.name.equals("blockToSectionCoord"), "single Y consumer");
        var use = uses.getLast();
        int slot = store.var;
        m.instructions.remove(position);
        m.instructions.remove(y);
        m.instructions.insertBefore(use, position);
        m.instructions.insertBefore(use, y);
        m.instructions.remove(use);
        m.instructions.remove(store);
        for (var insn : code(m)) {
            if (insn instanceof VarInsnNode v && v.var > slot) v.var--;
            if (insn instanceof IincInsnNode v && v.var > slot) v.var--;
        }
    }

    private static void shareLoopUpdate(MethodNode m) {
        // Merge identical back-edge updates to the same loop header.
        var c = code(m);
        for (int a = 0; a + 1 < c.size(); a++) {
            if (!(c.get(a) instanceof IincInsnNode early) || !(c.get(a+1) instanceof JumpInsnNode back)
                    || back.getOpcode() != GOTO) continue;
            for (int b = a + 2; b + 1 < c.size(); b++) {
                if (!(c.get(b) instanceof IincInsnNode late) || !(c.get(b+1) instanceof JumpInsnNode tail)
                        || (tail.getOpcode() != GOTO || back.label != tail.label)
                        || early.var != late.var || early.incr != late.incr) continue;
                var join = new LabelNode();
                m.instructions.insertBefore(late, join);
                m.instructions.remove(early);
                back.label = join;
                return;
            }
        }
        throw new IllegalStateException("duplicate loop update not found");
    }

    private static void splitInductionVariable(MethodNode m) {
        // Give the immutable start value and mutable counter independent lifetimes.
        var c = code(m);
        JumpInsnNode latch = (JumpInsnNode) c.get(c.size() - 2);
        var increment = (IincInsnNode) c.get(c.size() - 3);
        check(latch.getOpcode() == GOTO && indexOf(latch.label) < indexOf(increment), "outer latch");
        int header = indexOf(latch.label);
        var load = (VarInsnNode) c.get(header);
        check(load.getOpcode() == ILOAD && load.var == increment.var, "outer loop counter");
        int initialSlot = load.var;
        int counterSlot = ((VarInsnNode) c.get(header + 1)).var + 1;
        for (var insn : c) {
            if (insn instanceof VarInsnNode v && v.var >= counterSlot) v.var++;
            if (insn instanceof IincInsnNode v && v.var >= counterSlot) v.var++;
        }
        for (var insn : c.subList(header, c.size())) {
            if (insn instanceof VarInsnNode v && v.var == initialSlot) v.var = counterSlot;
            if (insn instanceof IincInsnNode v && v.var == initialSlot) v.var = counterSlot;
        }
        m.instructions.insertBefore(latch.label, new VarInsnNode(ILOAD, initialSlot));
        m.instructions.insertBefore(latch.label, new VarInsnNode(ISTORE, counterSlot));
    }

    private static MethodNode transformSky(MethodNode donor) {
        // Labels stay in the instruction list for the branch edges. The bridge supplies debug metadata.
        specializeInput(donor);
        inlineCoordinate(donor);
        shareLoopUpdate(donor);
        splitInductionVariable(donor);
        return donor;
    }

}
