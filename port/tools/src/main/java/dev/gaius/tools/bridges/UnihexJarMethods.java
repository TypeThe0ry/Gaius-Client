package dev.gaius.tools.bridges;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.jar.JarFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.VarInsnNode;

/** Reads the method bodies used by the local font bridge. Debug metadata belongs to the bridge. */
final class UnihexJarMethods implements Opcodes {
    static final String PROVIDER = "net/minecraft/client/gui/font/providers/UnihexProvider";
    static final String GLYPH = PROVIDER + "$Glyph";
    static final String BRIDGE = "net/minecraft/client/gui/font/providers/BrowserUnihexLoader";

    private UnihexJarMethods() {}

    static ClassNode read(JarFile jar, String owner) throws IOException {
        var entry = jar.getJarEntry(owner + ".class");
        if (entry == null) {
            throw new IOException("Missing class " + owner + " in " + jar.getName());
        }
        var node = new ClassNode();
        try (var stream = jar.getInputStream(entry)) {
            new ClassReader(stream).accept(node, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
        }
        return node;
    }

    static List<AbstractInsnNode> body(ClassNode owner, String name, String descriptor) {
        var method = owner.methods.stream().filter(m -> m.name.equals(name) && m.desc.equals(descriptor))
                .findFirst().orElseThrow(() -> unsupported(owner.name + "." + name + descriptor));
        // The glyph methods adapted here are straight-line methods. Never drop branch labels silently.
        if (!method.tryCatchBlocks.isEmpty()) {
            throw unsupported(owner.name + "." + name + " exception handlers");
        }
        var instructions = new ArrayList<AbstractInsnNode>();
        for (var instruction : method.instructions) {
            if (instruction.getOpcode() < 0) {
                throw unsupported(owner.name + "." + name + " control flow");
            }
            instructions.add(instruction);
        }
        return instructions;
    }

    static void width(MethodVisitor output, ClassNode glyph, int left, int right) {
        var instructions = body(glyph, "width", "()I");
        expect(instructions.getLast().getOpcode() == IRETURN, "glyph width return");
        for (int i = 0; i < instructions.size() - 1; i++) {
            var instruction = instructions.get(i);
            if (instruction instanceof VarInsnNode var && var.getOpcode() == ALOAD && var.var == 0) {
                expect(instructions.get(i + 1) instanceof FieldInsnNode, "glyph width field access");
                var field = (FieldInsnNode) instructions.get(++i);
                expect(field.getOpcode() == GETFIELD && field.owner.equals(GLYPH) && field.desc.equals("I"),
                        "glyph width field access");
                int parameter = switch (field.name) {
                    case "left" -> left;
                    case "right" -> right;
                    default -> throw unsupported("glyph width field " + field.name);
                };
                output.visitVarInsn(ILOAD, parameter);
            } else {
                instruction.accept(output);
            }
        }
    }

    static List<AbstractInsnNode> flattenCapture(ClassNode owner, String name, String descriptor,
                                                  String target) {
        var original = body(owner, name, descriptor);
        var result = new ArrayList<AbstractInsnNode>();
        for (int i = 0; i < original.size(); i++) {
            var instruction = original.get(i);
            if (instruction instanceof FieldInsnNode outer && outer.owner.equals(owner.name)
                    && outer.name.equals("this$0") && outer.getOpcode() == GETFIELD) {
                var member = original.get(++i);
                if (member instanceof MethodInsnNode call && call.owner.equals(GLYPH)
                        && call.name.equals("width") && call.desc.equals("()I")) {
                    result.add(new FieldInsnNode(GETFIELD, target, "val$width", "I"));
                } else if (member instanceof FieldInsnNode field && field.owner.equals(GLYPH)
                        && field.getOpcode() == GETFIELD) {
                    result.add(new FieldInsnNode(GETFIELD, target, "val$" + field.name, field.desc));
                } else {
                    throw unsupported(owner.name + "." + name + " glyph access");
                }
            } else {
                result.add(instruction);
            }
        }
        return result;
    }

    static void expect(boolean condition, String context) {
        if (!condition) {
            throw unsupported(context);
        }
    }

    private static IllegalArgumentException unsupported(String context) {
        return new IllegalArgumentException("Unsupported UnihexProvider shape: " + context);
    }
}
