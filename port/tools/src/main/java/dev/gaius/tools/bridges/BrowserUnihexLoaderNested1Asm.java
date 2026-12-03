package dev.gaius.tools.bridges;

import java.io.IOException;
import java.util.jar.JarFile;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.FieldVisitor;
import org.objectweb.asm.Label;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/** ASM description of the Gaius-authored BrowserUnihexLoader$1 bridge. */
public final class BrowserUnihexLoaderNested1Asm implements Opcodes {
    private BrowserUnihexLoaderNested1Asm() {}

    public static byte[] emit(JarFile jar) throws IOException {
        var glyph = UnihexJarMethods.read(jar, UnihexJarMethods.GLYPH + "$1");
        ClassWriter classWriter = new ClassWriter(0);
        FieldVisitor fieldVisitor;

        classWriter.visit(V21, ACC_SUPER, "net/minecraft/client/gui/font/providers/BrowserUnihexLoader$1", null, "java/lang/Object", new String[] { "com/mojang/blaze3d/font/GlyphInfo" });

        classWriter.visitSource("BrowserUnihexLoader.java", null);

        classWriter.visitNestHost("net/minecraft/client/gui/font/providers/BrowserUnihexLoader");

        classWriter.visitOuterClass("net/minecraft/client/gui/font/providers/BrowserUnihexLoader", "glyphInfo", "(II)Lcom/mojang/blaze3d/font/GlyphInfo;");

        classWriter.visitInnerClass("net/minecraft/client/gui/font/providers/BrowserUnihexLoader$1", null, null, 0);

        {
            fieldVisitor = classWriter.visitField(ACC_FINAL | ACC_SYNTHETIC, "val$width", "I", null, null);
            fieldVisitor.visitEnd();
        }
        emitConstructor(classWriter);
        emitGetAdvance(classWriter, glyph);
        emitGetShadowOffset(classWriter, glyph);
        emitGetBoldOffset(classWriter, glyph);
        classWriter.visitEnd();
        return classWriter.toByteArray();
    }

    private static void emitConstructor(ClassWriter classWriter) {
        MethodVisitor methodVisitor = classWriter.visitMethod(0, "<init>", "(I)V", "()V", null);
        methodVisitor.visitCode();
        Label label0 = new Label();
        methodVisitor.visitLabel(label0);
        methodVisitor.visitLineNumber(323, label0);
        methodVisitor.visitVarInsn(ALOAD, 0);
        methodVisitor.visitVarInsn(ILOAD, 1);
        methodVisitor.visitFieldInsn(PUTFIELD, "net/minecraft/client/gui/font/providers/BrowserUnihexLoader$1", "val$width", "I");
        methodVisitor.visitVarInsn(ALOAD, 0);
        methodVisitor.visitMethodInsn(INVOKESPECIAL, "java/lang/Object", "<init>", "()V", false);
        methodVisitor.visitInsn(RETURN);
        Label label1 = new Label();
        methodVisitor.visitLabel(label1);
        methodVisitor.visitLocalVariable("this", "Lnet/minecraft/client/gui/font/providers/BrowserUnihexLoader$1;", null, label0, label1, 0);
        methodVisitor.visitMaxs(2, 2);
        methodVisitor.visitEnd();
    }

    private static void emitGetAdvance(ClassWriter classWriter, ClassNode glyph) {
        MethodVisitor methodVisitor = classWriter.visitMethod(ACC_PUBLIC, "getAdvance", "()F", null, null);
        methodVisitor.visitCode();
        Label label0 = new Label();
        methodVisitor.visitLabel(label0);
        methodVisitor.visitLineNumber(326, label0);
        var body = UnihexJarMethods.flattenCapture(glyph, "getAdvance", "()F", UnihexJarMethods.BRIDGE + "$1");
        // This bridge uses integral glyph spacing even on profiles with floating-point spacing.
        if (body.size() == 8 && body.get(2).getOpcode() == I2F) {
            UnihexJarMethods.expect(body.get(3).getOpcode() == FCONST_2 && body.get(4).getOpcode() == FDIV
                    && body.get(5).getOpcode() == FCONST_1 && body.get(6).getOpcode() == FADD
                    && body.getLast().getOpcode() == FRETURN, "floating-point glyph advance");
            body.remove(2);
            body.set(2, new InsnNode(ICONST_0 + (body.get(2).getOpcode() - FCONST_0)));
            body.set(3, new InsnNode(IDIV));
            body.set(4, new InsnNode(ICONST_0 + (body.get(4).getOpcode() - FCONST_0)));
            body.set(5, new InsnNode(IADD));
            body.add(6, new InsnNode(I2F));
        }
        for (var instruction : body) {
            instruction.accept(methodVisitor);
        }
        Label label1 = new Label();
        methodVisitor.visitLabel(label1);
        methodVisitor.visitLocalVariable("this", "Lnet/minecraft/client/gui/font/providers/BrowserUnihexLoader$1;", null, label0, label1, 0);
        methodVisitor.visitMaxs(2, 1);
        methodVisitor.visitEnd();
    }

    private static void emitGetShadowOffset(ClassWriter classWriter, ClassNode glyph) {
        MethodVisitor methodVisitor = classWriter.visitMethod(ACC_PUBLIC, "getShadowOffset", "()F", null, null);
        methodVisitor.visitCode();
        Label label0 = new Label();
        methodVisitor.visitLabel(label0);
        methodVisitor.visitLineNumber(331, label0);
        for (var instruction : UnihexJarMethods.body(glyph, "getShadowOffset", "()F")) {
            instruction.accept(methodVisitor);
        }
        Label label1 = new Label();
        methodVisitor.visitLabel(label1);
        methodVisitor.visitLocalVariable("this", "Lnet/minecraft/client/gui/font/providers/BrowserUnihexLoader$1;", null, label0, label1, 0);
        methodVisitor.visitMaxs(1, 1);
        methodVisitor.visitEnd();
    }

    private static void emitGetBoldOffset(ClassWriter classWriter, ClassNode glyph) {
        MethodVisitor methodVisitor = classWriter.visitMethod(ACC_PUBLIC, "getBoldOffset", "()F", null, null);
        methodVisitor.visitCode();
        Label label0 = new Label();
        methodVisitor.visitLabel(label0);
        methodVisitor.visitLineNumber(336, label0);
        for (var instruction : UnihexJarMethods.body(glyph, "getBoldOffset", "()F")) {
            instruction.accept(methodVisitor);
        }
        Label label1 = new Label();
        methodVisitor.visitLabel(label1);
        methodVisitor.visitLocalVariable("this", "Lnet/minecraft/client/gui/font/providers/BrowserUnihexLoader$1;", null, label0, label1, 0);
        methodVisitor.visitMaxs(1, 1);
        methodVisitor.visitEnd();
    }
}
