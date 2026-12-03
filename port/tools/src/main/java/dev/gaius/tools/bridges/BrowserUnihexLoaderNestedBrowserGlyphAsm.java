package dev.gaius.tools.bridges;

import java.io.IOException;
import java.util.Arrays;
import java.util.jar.JarFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Handle;
import org.objectweb.asm.Label;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.InvokeDynamicInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;

/** Builds the browser glyph record from the glyph record in a local named client jar. */
public final class BrowserUnihexLoaderNestedBrowserGlyphAsm implements Opcodes {
    private static final String UNBAKED_GLYPH = "com/mojang/blaze3d/font/UnbakedGlyph";
    private static final String STITCHER = UNBAKED_GLYPH + "$Stitcher";
    private static final String GLYPH_INFO = "Lcom/mojang/blaze3d/font/GlyphInfo;";
    private static final String BAKED_GLYPH = "Lnet/minecraft/client/gui/font/glyphs/BakedGlyph;";
    private static final int RECORD_LINE = 269;

    private BrowserUnihexLoaderNestedBrowserGlyphAsm() {}

    public static byte[] emit(JarFile jar) throws IOException {
        RecordBridge bridge = new RecordBridge(jar, "Glyph", "BrowserGlyph", UNBAKED_GLYPH);
        bridge.innerInterface(STITCHER, UNBAKED_GLYPH, "Stitcher");
        bridge.components("contents", RecordBridge.LINE_DATA_TYPE, "left", "I", "right", "I");
        bridge.copy("<init>", "(" + RecordBridge.LINE_DATA_TYPE + "II)V", RECORD_LINE,
                "contents", "left", "right");
        emitInfo(bridge);
        emitBake(bridge);
        bridge.objectMethods(RECORD_LINE);
        bridge.copy("contents", "()" + RecordBridge.LINE_DATA_TYPE, RECORD_LINE);
        bridge.copy("left", "()I", RECORD_LINE);
        bridge.copy("right", "()I", RECORD_LINE);
        return bridge.finish();
    }

    private static void emitInfo(RecordBridge bridge) {
        var body = bridge.method(ACC_PUBLIC, "info", "()" + GLYPH_INFO, 273);
        MethodVisitor mv = body.visitor;
        loadField(mv, bridge, "left", "I");
        loadField(mv, bridge, "right", "I");
        mv.visitMethodInsn(INVOKESTATIC, RecordBridge.OUTER, "glyphInfo", "(II)" + GLYPH_INFO, false);
        mv.visitInsn(ARETURN);
        body.end(2, 1);
    }

    private static void emitBake(RecordBridge bridge) {
        String stitcherType = "L" + STITCHER + ";";
        var body = bridge.method(ACC_PUBLIC, "bake", "(" + stitcherType + ")" + BAKED_GLYPH, 278, "stitcher");
        MethodVisitor mv = body.visitor;
        mv.visitVarInsn(ALOAD, 1);
        loadField(mv, bridge, "contents", RecordBridge.LINE_DATA_TYPE);
        loadField(mv, bridge, "left", "I");
        loadField(mv, bridge, "right", "I");
        mv.visitMethodInsn(INVOKESTATIC, RecordBridge.OUTER, "bakeGlyph",
                "(" + stitcherType + RecordBridge.LINE_DATA_TYPE + "II)" + BAKED_GLYPH, false);
        mv.visitInsn(ARETURN);
        body.end(4, 2);
    }

    private static void loadField(MethodVisitor mv, RecordBridge bridge, String name, String descriptor) {
        mv.visitVarInsn(ALOAD, 0);
        mv.visitFieldInsn(GETFIELD, bridge.owner, name, descriptor);
    }

    /** Shared record scaffolding. Read donor code without its constant pool or debug metadata. */
    static final class RecordBridge {
        private static final String PACKAGE = "net/minecraft/client/gui/font/providers/";
        private static final String DONOR = PACKAGE + "UnihexProvider";
        private static final String OUTER = PACKAGE + "BrowserUnihexLoader";
        private static final String LINE_DATA = DONOR + "$LineData";
        private static final String LINE_DATA_TYPE = "L" + LINE_DATA + ";";

        private final ClassNode source = new ClassNode();
        private final ClassWriter writer = new ClassWriter(0);
        private final String owner;
        private final boolean renameRows;

        RecordBridge(JarFile jar, String donor, String nested, String implemented) throws IOException {
            String sourceName = DONOR + "$" + donor;
            var entry = jar.getJarEntry(sourceName + ".class");
            if (entry == null) {
                throw new IOException("Missing " + sourceName + ".class in " + jar.getName());
            }
            try (var stream = jar.getInputStream(entry)) {
                new ClassReader(stream).accept(source, ClassReader.SKIP_DEBUG);
            } catch (IllegalArgumentException e) {
                throw new IOException("Cannot read " + entry.getName() + " from " + jar.getName(), e);
            }
            if (!sourceName.equals(source.name) || (source.access & ACC_RECORD) == 0) {
                throw new IOException("Expected record " + sourceName + " in " + jar.getName());
            }

            owner = OUTER + "$" + nested;
            renameRows = LINE_DATA.equals(implemented);
            writer.visit(V21, ACC_FINAL | ACC_SUPER | ACC_RECORD, owner, null, "java/lang/Record",
                    new String[] {implemented});
            writer.visitSource("BrowserUnihexLoader.java", null);
            writer.visitNestHost(OUTER);
            writer.visitInnerClass(owner, OUTER, nested, ACC_PRIVATE | ACC_FINAL | ACC_STATIC);
            innerInterface(LINE_DATA, DONOR, "LineData");
        }

        static byte[] lines(JarFile jar, String family, String arrayType, int recordLine,
                boolean widthComponent) throws IOException {
            RecordBridge bridge = new RecordBridge(jar, family + "Contents", family + "Lines", LINE_DATA);
            if (widthComponent) {
                bridge.components("rows", arrayType, "bitWidth", "I");
                bridge.copy("<init>", "(" + arrayType + "I)V", recordLine, "rows", "bitWidth");
            } else {
                bridge.components("rows", arrayType);
                bridge.copy("<init>", "(" + arrayType + ")V", recordLine, "rows");
            }
            bridge.copy("line", "(I)I", recordLine + 3, "row");
            if (!widthComponent) {
                bridge.copy("bitWidth", "()I", recordLine + 8);
            }
            bridge.objectMethods(recordLine);
            bridge.copy("contents", "()" + arrayType, recordLine);
            if (widthComponent) {
                bridge.copy("bitWidth", "()I", recordLine);
            }
            return bridge.finish();
        }

        private void innerInterface(String name, String enclosing, String simpleName) {
            writer.visitInnerClass(name, enclosing, simpleName, ACC_PUBLIC | ACC_STATIC | ACC_ABSTRACT | ACC_INTERFACE);
        }

        private void components(String... namesAndTypes) {
            writer.visitInnerClass("java/lang/invoke/MethodHandles$Lookup", "java/lang/invoke/MethodHandles", "Lookup",
                    ACC_PUBLIC | ACC_FINAL | ACC_STATIC);
            for (int i = 0; i < namesAndTypes.length; i += 2) {
                writer.visitRecordComponent(namesAndTypes[i], namesAndTypes[i + 1], null).visitEnd();
            }
            for (int i = 0; i < namesAndTypes.length; i += 2) {
                writer.visitField(ACC_PRIVATE | ACC_FINAL, namesAndTypes[i], namesAndTypes[i + 1], null, null).visitEnd();
            }
        }

        private void objectMethods(int line) throws IOException {
            copy("toString", "()Ljava/lang/String;", line);
            copy("hashCode", "()I", line);
            copy("equals", "(Ljava/lang/Object;)Z", line, "o");
        }

        private void copy(String name, String descriptor, int line, String... locals) throws IOException {
            MethodNode donor = source.methods.stream()
                    .filter(m -> name.equals(m.name) && descriptor.equals(m.desc))
                    .findFirst().orElseThrow(() -> new IOException("Missing donor method " + source.name + "." + name + descriptor));
            int access = switch (name) {
                case "<init>" -> ACC_PRIVATE;
                case "toString", "hashCode", "equals" -> ACC_PUBLIC | ACC_FINAL;
                default -> ACC_PUBLIC;
            };
            // The named legacy glyph constructor has package access. Use the browser ABI on every version.
            if ((donor.access & ACC_STATIC) != 0 || donor.instructions.size() == 0 || !donor.tryCatchBlocks.isEmpty()) {
                throw unsupported(donor);
            }
            var body = method(access, memberName(name), descriptor, line, locals);
            for (var instruction : donor.instructions) {
                switch (instruction.getType()) {
                    case AbstractInsnNode.LABEL -> { }
                    case AbstractInsnNode.FIELD_INSN -> {
                        var field = (FieldInsnNode) instruction;
                        if (!field.owner.equals(source.name)) throw unsupported(donor);
                        body.visitor.visitFieldInsn(field.getOpcode(), owner, memberName(field.name), field.desc);
                    }
                    case AbstractInsnNode.INVOKE_DYNAMIC_INSN -> {
                        var dynamic = (InvokeDynamicInsnNode) instruction;
                        if (!dynamic.bsm.getOwner().equals("java/lang/runtime/ObjectMethods")) throw unsupported(donor);
                        Object[] arguments = Arrays.stream(dynamic.bsmArgs).map(this::recordArgument).toArray();
                        body.visitor.visitInvokeDynamicInsn(dynamic.name, relocate(dynamic.desc), dynamic.bsm, arguments);
                    }
                    case AbstractInsnNode.METHOD_INSN -> {
                        var call = (MethodInsnNode) instruction;
                        if (!call.owner.equals("java/lang/Record") || !call.name.equals("<init>")) {
                            throw unsupported(donor);
                        }
                        call.accept(body.visitor);
                    }
                    case AbstractInsnNode.INSN, AbstractInsnNode.INT_INSN, AbstractInsnNode.VAR_INSN ->
                            instruction.accept(body.visitor);
                    default -> throw unsupported(donor);
                }
            }
            body.end(donor.maxStack, donor.maxLocals);
        }

        private IOException unsupported(MethodNode donor) {
            return new IOException("Unsupported donor method " + source.name + "." + donor.name + donor.desc);
        }

        private String memberName(String name) {
            return renameRows && name.equals("contents") ? "rows" : name;
        }

        private String relocate(String descriptor) {
            return descriptor.replace("L" + source.name + ";", "L" + owner + ";");
        }

        private Object recordArgument(Object argument) {
            return switch (argument) {
                case Type type -> Type.getType(relocate(type.getDescriptor()));
                case Handle handle when handle.getOwner().equals(source.name) ->
                        new Handle(handle.getTag(), owner, memberName(handle.getName()), handle.getDesc(), handle.isInterface());
                case String names -> String.join(";", Arrays.stream(names.split(";"))
                        .map(this::memberName).toList());
                default -> argument;
            };
        }

        private Body method(int access, String name, String descriptor, int line, String... locals) {
            return new Body(writer.visitMethod(access, name, descriptor, null, null), owner,
                    name, descriptor, line, locals);
        }

        private byte[] finish() {
            writer.visitEnd();
            return writer.toByteArray();
        }
    }

    /** Restores the browser source line and local names while retaining the donor's code. */
    private static final class Body {
        private final MethodVisitor visitor;
        private final String owner;
        private final Type[] arguments;
        private final String[] locals;
        private final Label start = new Label();

        Body(MethodVisitor visitor, String owner, String name, String descriptor, int line, String[] locals) {
            this.visitor = visitor;
            this.owner = owner;
            this.arguments = Type.getArgumentTypes(descriptor);
            this.locals = locals;
            if (name.equals("<init>")) {
                for (String local : locals) visitor.visitParameter(local, 0);
            }
            visitor.visitCode();
            visitor.visitLabel(start);
            visitor.visitLineNumber(line, start);
        }

        void end(int maxStack, int maxLocals) {
            Label end = new Label();
            visitor.visitLabel(end);
            visitor.visitLocalVariable("this", "L" + owner + ";", null, start, end, 0);
            int slot = 1;
            for (int i = 0; i < locals.length; i++) {
                visitor.visitLocalVariable(locals[i], arguments[i].getDescriptor(), null, start, end, slot);
                slot += arguments[i].getSize();
            }
            visitor.visitMaxs(maxStack, maxLocals);
            visitor.visitEnd();
        }
    }
}
