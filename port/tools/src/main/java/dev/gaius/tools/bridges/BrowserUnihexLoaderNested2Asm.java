package dev.gaius.tools.bridges;

import java.io.IOException;
import java.util.List;
import java.util.jar.JarFile;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.VarInsnNode;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.FieldVisitor;
import org.objectweb.asm.Label;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/** ASM description of the Gaius-authored BrowserUnihexLoader$2 bridge. */
public final class BrowserUnihexLoaderNested2Asm implements Opcodes {
    private BrowserUnihexLoaderNested2Asm() {}

    public static byte[] emit(JarFile jar, boolean legacy, boolean renderpearl) throws IOException {
        var glyph = UnihexJarMethods.read(jar, UnihexJarMethods.GLYPH + "$2");
        ClassWriter classWriter = new ClassWriter(0);
        String texture = renderpearl ? "Lcom/mojang/renderpearl/api/textures/GpuTexture;"
                : "Lcom/mojang/blaze3d/textures/GpuTexture;";
        String memFree = legacy ? "(Ljava/nio/Buffer;)V" : "(Ljava/nio/IntBuffer;)V";
        FieldVisitor fieldVisitor;

        classWriter.visit(V21, ACC_SUPER, "net/minecraft/client/gui/font/providers/BrowserUnihexLoader$2", null, "java/lang/Object", new String[] { "com/mojang/blaze3d/font/GlyphBitmap" });

        classWriter.visitSource("BrowserUnihexLoader.java", null);

        classWriter.visitNestHost("net/minecraft/client/gui/font/providers/BrowserUnihexLoader");

        classWriter.visitOuterClass("net/minecraft/client/gui/font/providers/BrowserUnihexLoader", "bakeGlyph", "(Lcom/mojang/blaze3d/font/UnbakedGlyph$Stitcher;Lnet/minecraft/client/gui/font/providers/UnihexProvider$LineData;II)Lnet/minecraft/client/gui/font/glyphs/BakedGlyph;");

        classWriter.visitInnerClass("net/minecraft/client/gui/font/providers/BrowserUnihexLoader$2", null, null, 0);

        classWriter.visitInnerClass("net/minecraft/client/gui/font/providers/UnihexProvider$LineData", "net/minecraft/client/gui/font/providers/UnihexProvider", "LineData", ACC_PUBLIC | ACC_STATIC | ACC_ABSTRACT | ACC_INTERFACE);

        classWriter.visitInnerClass("com/mojang/blaze3d/font/UnbakedGlyph$Stitcher", "com/mojang/blaze3d/font/UnbakedGlyph", "Stitcher", ACC_PUBLIC | ACC_STATIC | ACC_ABSTRACT | ACC_INTERFACE);

        {
            fieldVisitor = classWriter.visitField(ACC_FINAL | ACC_SYNTHETIC, "val$width", "I", null, null);
            fieldVisitor.visitEnd();
        }
        {
            fieldVisitor = classWriter.visitField(ACC_FINAL | ACC_SYNTHETIC, "val$contents", "Lnet/minecraft/client/gui/font/providers/UnihexProvider$LineData;", null, null);
            fieldVisitor.visitEnd();
        }
        {
            fieldVisitor = classWriter.visitField(ACC_FINAL | ACC_SYNTHETIC, "val$left", "I", null, null);
            fieldVisitor.visitEnd();
        }
        {
            fieldVisitor = classWriter.visitField(ACC_FINAL | ACC_SYNTHETIC, "val$right", "I", null, null);
            fieldVisitor.visitEnd();
        }
        emitConstructor(classWriter);
        emitGetOversample(classWriter, glyph);
        emitGetPixelWidth(classWriter, glyph);
        emitGetPixelHeight(classWriter, glyph);
        emitUpload(classWriter, glyph, texture, memFree);
        emitIsColored(classWriter, glyph);
        classWriter.visitEnd();
        return classWriter.toByteArray();
    }

    private static void emitConstructor(ClassWriter classWriter) {
        MethodVisitor methodVisitor = classWriter.visitMethod(0, "<init>", "(ILnet/minecraft/client/gui/font/providers/UnihexProvider$LineData;II)V", "()V", null);
        methodVisitor.visitCode();
        Label label0 = new Label();
        methodVisitor.visitLabel(label0);
        methodVisitor.visitLineNumber(345, label0);
        methodVisitor.visitVarInsn(ALOAD, 0);
        methodVisitor.visitVarInsn(ILOAD, 1);
        methodVisitor.visitFieldInsn(PUTFIELD, "net/minecraft/client/gui/font/providers/BrowserUnihexLoader$2", "val$width", "I");
        methodVisitor.visitVarInsn(ALOAD, 0);
        methodVisitor.visitVarInsn(ALOAD, 2);
        methodVisitor.visitFieldInsn(PUTFIELD, "net/minecraft/client/gui/font/providers/BrowserUnihexLoader$2", "val$contents", "Lnet/minecraft/client/gui/font/providers/UnihexProvider$LineData;");
        methodVisitor.visitVarInsn(ALOAD, 0);
        methodVisitor.visitVarInsn(ILOAD, 3);
        methodVisitor.visitFieldInsn(PUTFIELD, "net/minecraft/client/gui/font/providers/BrowserUnihexLoader$2", "val$left", "I");
        methodVisitor.visitVarInsn(ALOAD, 0);
        methodVisitor.visitVarInsn(ILOAD, 4);
        methodVisitor.visitFieldInsn(PUTFIELD, "net/minecraft/client/gui/font/providers/BrowserUnihexLoader$2", "val$right", "I");
        methodVisitor.visitVarInsn(ALOAD, 0);
        methodVisitor.visitMethodInsn(INVOKESPECIAL, "java/lang/Object", "<init>", "()V", false);
        methodVisitor.visitInsn(RETURN);
        Label label1 = new Label();
        methodVisitor.visitLabel(label1);
        methodVisitor.visitLocalVariable("this", "Lnet/minecraft/client/gui/font/providers/BrowserUnihexLoader$2;", null, label0, label1, 0);
        methodVisitor.visitMaxs(2, 5);
        methodVisitor.visitEnd();
    }

    private static void emitGetOversample(ClassWriter classWriter, ClassNode glyph) {
        MethodVisitor methodVisitor = classWriter.visitMethod(ACC_PUBLIC, "getOversample", "()F", null, null);
        methodVisitor.visitCode();
        Label label0 = new Label();
        methodVisitor.visitLabel(label0);
        methodVisitor.visitLineNumber(348, label0);
        for (var instruction : UnihexJarMethods.body(glyph, "getOversample", "()F")) {
            instruction.accept(methodVisitor);
        }
        Label label1 = new Label();
        methodVisitor.visitLabel(label1);
        methodVisitor.visitLocalVariable("this", "Lnet/minecraft/client/gui/font/providers/BrowserUnihexLoader$2;", null, label0, label1, 0);
        methodVisitor.visitMaxs(1, 1);
        methodVisitor.visitEnd();
    }

    private static void emitGetPixelWidth(ClassWriter classWriter, ClassNode glyph) {
        MethodVisitor methodVisitor = classWriter.visitMethod(ACC_PUBLIC, "getPixelWidth", "()I", null, null);
        methodVisitor.visitCode();
        Label label0 = new Label();
        methodVisitor.visitLabel(label0);
        methodVisitor.visitLineNumber(353, label0);
        for (var instruction : UnihexJarMethods.flattenCapture(glyph, "getPixelWidth", "()I", UnihexJarMethods.BRIDGE + "$2")) {
            instruction.accept(methodVisitor);
        }
        Label label1 = new Label();
        methodVisitor.visitLabel(label1);
        methodVisitor.visitLocalVariable("this", "Lnet/minecraft/client/gui/font/providers/BrowserUnihexLoader$2;", null, label0, label1, 0);
        methodVisitor.visitMaxs(1, 1);
        methodVisitor.visitEnd();
    }

    private static void emitGetPixelHeight(ClassWriter classWriter, ClassNode glyph) {
        MethodVisitor methodVisitor = classWriter.visitMethod(ACC_PUBLIC, "getPixelHeight", "()I", null, null);
        methodVisitor.visitCode();
        Label label0 = new Label();
        methodVisitor.visitLabel(label0);
        methodVisitor.visitLineNumber(358, label0);
        for (var instruction : UnihexJarMethods.body(glyph, "getPixelHeight", "()I")) {
            instruction.accept(methodVisitor);
        }
        Label label1 = new Label();
        methodVisitor.visitLabel(label1);
        methodVisitor.visitLocalVariable("this", "Lnet/minecraft/client/gui/font/providers/BrowserUnihexLoader$2;", null, label0, label1, 0);
        methodVisitor.visitMaxs(1, 1);
        methodVisitor.visitEnd();
    }

    private static void emitUpload(ClassWriter classWriter, ClassNode glyph, String texture, String memFree) {
        var descriptor = "(II" + texture + ")V";
        var code = UnihexJarMethods.flattenCapture(glyph, "upload", descriptor, UnihexJarMethods.BRIDGE + "$2");
        int allocated = call(code, "memAllocInt") + 2;
        int unpacked = call(code, "unpackBitsToBytes") + 1;
        int encoder = call(code, "getDevice");
        int buffer = call(code, "memByteBuffer");
        int write = call(code, "writeToTexture");
        int release = call(code, "memFree");
        int coordinates = buffer + 1;
        while (coordinates < write && (!(code.get(coordinates) instanceof VarInsnNode var)
                || var.getOpcode() != ILOAD || var.var != 1)) {
            coordinates++;
        }
        UnihexJarMethods.expect(allocated < unpacked && unpacked < encoder && encoder + 2 < buffer
                && coordinates < write && write + 1 < release && release == code.size() - 2,
                "glyph upload phases");
        UnihexJarMethods.expect(((MethodInsnNode) code.get(release)).desc.equals(memFree), "glyph memFree ABI");
        MethodVisitor methodVisitor = classWriter.visitMethod(ACC_PUBLIC, "upload", "(II" + texture + ")V", null, null);
        methodVisitor.visitCode();
        Label label0 = new Label();
        methodVisitor.visitLabel(label0);
        methodVisitor.visitLineNumber(363, label0);
        replay(methodVisitor, code, 0, allocated);
        Label label1 = new Label();
        methodVisitor.visitLabel(label1);
        methodVisitor.visitLineNumber(364, label1);
        replay(methodVisitor, code, allocated, unpacked);
        Label label2 = new Label();
        methodVisitor.visitLabel(label2);
        methodVisitor.visitLineNumber(365, label2);
        replay(methodVisitor, code, unpacked, encoder);
        Label label3 = new Label();
        methodVisitor.visitLabel(label3);
        methodVisitor.visitLineNumber(366, label3);
        methodVisitor.visitFieldInsn(GETSTATIC, "dev/gaius/browser/ops/VersionOps", "INSTANCE", "Ldev/gaius/browser/ops/VersionOps;");
        replay(methodVisitor, code, call(code, "createCommandEncoder") + 1, buffer);
        Label label4 = new Label();
        methodVisitor.visitLabel(label4);
        methodVisitor.visitLineNumber(367, label4);
        code.get(buffer).accept(methodVisitor);
        // VersionOps provides the backend, level, layer and texture format for this profile.
        replay(methodVisitor, code, coordinates, write);
        Label label5 = new Label();
        methodVisitor.visitLabel(label5);
        methodVisitor.visitLineNumber(366, label5);
        methodVisitor.visitMethodInsn(INVOKEINTERFACE, "dev/gaius/browser/ops/VersionOps", "uploadGlyph", "(" + texture + "Ljava/nio/ByteBuffer;IIII)V", true);
        Label label6 = new Label();
        methodVisitor.visitLabel(label6);
        methodVisitor.visitLineNumber(368, label6);
        replay(methodVisitor, code, write + 1, release + 1);
        Label label7 = new Label();
        methodVisitor.visitLabel(label7);
        methodVisitor.visitLineNumber(369, label7);
        code.getLast().accept(methodVisitor);
        Label label8 = new Label();
        methodVisitor.visitLabel(label8);
        methodVisitor.visitLocalVariable("this", "Lnet/minecraft/client/gui/font/providers/BrowserUnihexLoader$2;", null, label0, label8, 0);
        methodVisitor.visitLocalVariable("x", "I", null, label0, label8, 1);
        methodVisitor.visitLocalVariable("y", "I", null, label0, label8, 2);
        methodVisitor.visitLocalVariable("texture", texture, null, label0, label8, 3);
        methodVisitor.visitLocalVariable("pixels", "Ljava/nio/IntBuffer;", null, label1, label8, 4);
        methodVisitor.visitMaxs(7, 5);
        methodVisitor.visitEnd();
    }

    private static int call(List<AbstractInsnNode> body, String name) {
        for (int i = 0; i < body.size(); i++) {
            if (body.get(i) instanceof MethodInsnNode method && method.name.equals(name)) {
                return i;
            }
        }
        throw new IllegalArgumentException("Unsupported glyph upload: missing " + name);
    }

    private static void replay(MethodVisitor method, List<AbstractInsnNode> body, int from, int to) {
        for (int i = from; i < to; i++) {
            body.get(i).accept(method);
        }
    }

    private static void emitIsColored(ClassWriter classWriter, ClassNode glyph) {
        MethodVisitor methodVisitor = classWriter.visitMethod(ACC_PUBLIC, "isColored", "()Z", null, null);
        methodVisitor.visitCode();
        Label label0 = new Label();
        methodVisitor.visitLabel(label0);
        methodVisitor.visitLineNumber(373, label0);
        for (var instruction : UnihexJarMethods.body(glyph, "isColored", "()Z")) {
            instruction.accept(methodVisitor);
        }
        Label label1 = new Label();
        methodVisitor.visitLabel(label1);
        methodVisitor.visitLocalVariable("this", "Lnet/minecraft/client/gui/font/providers/BrowserUnihexLoader$2;", null, label0, label1, 0);
        methodVisitor.visitMaxs(1, 1);
        methodVisitor.visitEnd();
    }
}
