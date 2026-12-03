import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.LocalDateTime;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import java.util.zip.ZipOutputStream;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.*;

/** Finishing pass on disposable copies of the 26.3 WasmGC library overlays. */
public final class WorkerOverlayCompat implements Opcodes {
    private static final String ABSTRACT = "java/util/Spliterators$AbstractSpliterator";
    private static final String ASCII = "io/netty/util/AsciiString";

    // AbstractSpliteratorBrowserPatcher already supplied the members and changed
    // the superclass. A captured constructor can still call the old super(JI).
    private static boolean guava(ClassNode node) {
        boolean changed = node.innerClasses.removeIf(entry -> ABSTRACT.equals(entry.name));
        if (ABSTRACT.equals(node.superName)) {
            throw new IllegalStateException("Expected the prepared Guava overlay, not the launcher jar: " + node.name);
        }
        for (MethodNode method : node.methods) {
            for (var insn : method.instructions.toArray()) {
                if (!(insn instanceof MethodInsnNode call) || !call.owner.equals(ABSTRACT)) continue;
                if (!method.name.equals("<init>") || call.getOpcode() != INVOKESPECIAL ||
                        !call.name.equals("<init>") || !call.desc.equals("(JI)V") ||
                        !node.superName.equals("java/lang/Object") || !node.interfaces.contains("java/util/Spliterator") ||
                        node.fields.stream().noneMatch(f -> f.name.equals("gaiusRemaining") && f.desc.equals("J")) ||
                        node.fields.stream().noneMatch(f -> f.name.equals("gaiusCharacteristics") && f.desc.equals("I"))) {
                    throw new IllegalStateException("Unexpected Guava overlay shape in " + node.name);
                }
                InsnList init = new InsnList();
                int size, flags;
                if (node.name.equals("com/google/common/collect/ImmutableSortedSet$1") &&
                        method.desc.equals("(Lcom/google/common/collect/ImmutableSortedSet;JI)V")) {
                    // The 26.3 worker constructor reloads its original size and flags.
                    size = 2;
                    flags = 4;
                    init.add(new InsnNode(POP));
                    init.add(new InsnNode(POP2));
                    init.add(new VarInsnNode(ALOAD, 0));
                } else {
                    flags = method.maxLocals++;
                    size = method.maxLocals;
                    method.maxLocals += 2;
                    init.add(new VarInsnNode(ISTORE, flags));
                    init.add(new VarInsnNode(LSTORE, size));
                }
                init.add(new MethodInsnNode(INVOKESPECIAL, "java/lang/Object", "<init>", "()V", false));
                init.add(new VarInsnNode(ALOAD, 0));
                init.add(new VarInsnNode(LLOAD, size));
                init.add(new FieldInsnNode(PUTFIELD, node.name, "gaiusRemaining", "J"));
                init.add(new VarInsnNode(ALOAD, 0));
                init.add(new VarInsnNode(ILOAD, flags));
                init.add(new FieldInsnNode(PUTFIELD, node.name, "gaiusCharacteristics", "I"));
                method.instructions.insertBefore(call, init);
                method.instructions.remove(call);
                changed = true;
            }
        }
        return changed;
    }

    private static boolean ascii(ClassNode node) {
        var method = node.methods.stream().filter(m -> m.name.equals("toString") && m.desc.equals("(II)Ljava/lang/String;"))
                .findFirst().orElseThrow();
        String portable = "([BIILjava/nio/charset/Charset;)V";
        for (var insn : method.instructions.toArray()) {
            if (!(insn instanceof MethodInsnNode call) || call.getOpcode() != INVOKESPECIAL ||
                    !call.owner.equals("java/lang/String") || !call.name.equals("<init>")) continue;
            if (call.desc.equals(portable)) return false;
            if (!call.desc.equals("([BIII)V")) continue;
            // Replace the zero high byte with an explicit Latin-1 charset.
            for (var arg = call.getPrevious(); arg != null; arg = arg.getPrevious()) {
                if (arg instanceof FieldInsnNode f && f.getOpcode() == GETFIELD && f.owner.equals(ASCII)
                        && f.name.equals("value") && f.desc.equals("[B")) {
                    var zero = f.getNext();
                    while (zero != null && zero.getOpcode() < 0) zero = zero.getNext();
                    if (zero == null || zero.getOpcode() != ICONST_0) break;
                    // In the 26.3 field-offset decoder the worker passes end (slot 2)
                    // as the String count, even when start is nonzero.
                    if (call.getPrevious() instanceof VarInsnNode count && count.getOpcode() == ILOAD && count.var == 3
                            && count.getPrevious() instanceof InsnNode add && add.getOpcode() == IADD
                            && add.getPrevious() instanceof FieldInsnNode offset && offset.getOpcode() == GETFIELD
                            && offset.owner.equals(ASCII) && offset.name.equals("offset") && offset.desc.equals("I")) {
                        count.var = 2;
                    }
                    method.instructions.remove(zero);
                    method.instructions.insertBefore(call, new FieldInsnNode(GETSTATIC,
                            "java/nio/charset/StandardCharsets", "ISO_8859_1", "Ljava/nio/charset/Charset;"));
                    call.desc = portable;
                    return true;
                }
                // Offset may be obtained via this.arrayOffset(). Its call is
                // part of the slice, not the boundary of the String expression.
                if (arg.getOpcode() == NEW || arg instanceof JumpInsnNode) break;
            }
        }
        throw new IllegalStateException("Unrecognized AsciiString.toString(int,int) decoder");
    }

    public static void main(String[] args) throws IOException {
        if (args.length != 3 || !(args[0].equals("guava") || args[0].equals("netty"))) {
            throw new IllegalArgumentException("expected guava|netty INPUT.jar OUTPUT.jar");
        }
        boolean guava = args[0].equals("guava"), found = false;
        try (var src = new ZipFile(args[1]); var dst = new ZipOutputStream(Files.newOutputStream(Path.of(args[2]),
                java.nio.file.StandardOpenOption.CREATE_NEW))) {
            for (var entry : java.util.Collections.list(src.entries())) {
                var out = new ZipEntry(entry.getName());
                out.setTimeLocal(LocalDateTime.of(2000, 1, 1, 0, 0));
                dst.putNextEntry(out);
                try (var stream = src.getInputStream(entry)) {
                    if ((guava && entry.getName().endsWith(".class")) || entry.getName().equals(ASCII + ".class")) {
                        found = true;
                        byte[] bytes = stream.readAllBytes();
                        var node = new ClassNode();
                        new ClassReader(bytes).accept(node, 0);
                        if (guava ? guava(node) : ascii(node)) {
                            var writer = new ClassWriter(0);
                            node.accept(writer);
                            bytes = writer.toByteArray();
                        }
                        dst.write(bytes);
                    } else {
                        stream.transferTo(dst);
                    }
                }
                dst.closeEntry();
            }
        }
        if (!found) throw new IllegalStateException("No expected class entries in " + args[0]);
    }
}
