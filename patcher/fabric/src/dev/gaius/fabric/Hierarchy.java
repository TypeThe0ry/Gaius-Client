package dev.gaius.fabric;

import java.util.HashMap;
import java.util.Map;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.Opcodes;

/** Class hierarchy lookups over a set of class byte arrays (the input jar plus mod classes). */
final class Hierarchy {
    static final class Info {
        String name;
        String superName;
        String[] interfaces;
        int access;
    }

    private final Map<String, byte[]> sources = new HashMap<>();
    private final Map<String, Info> cache = new HashMap<>();

    void addAll(Map<String, byte[]> classes) {
        sources.putAll(classes);
    }

    boolean has(String name) {
        return sources.containsKey(name);
    }

    byte[] bytes(String name) {
        return sources.get(name);
    }

    Info info(String name) {
        Info i = cache.get(name);
        if (i != null) {
            return i;
        }
        byte[] b = sources.get(name);
        if (b == null) {
            return null;
        }
        ClassReader r = new ClassReader(b);
        i = new Info();
        i.name = name;
        i.superName = r.getSuperName();
        i.interfaces = r.getInterfaces();
        i.access = r.getAccess();
        cache.put(name, i);
        return i;
    }

    boolean isInterface(String name) {
        Info i = info(name);
        return i != null && (i.access & Opcodes.ACC_INTERFACE) != 0;
    }

    /** True if sub is the same as, extends or implements sup, as far as this hierarchy knows. */
    boolean isSubtype(String sub, String sup) {
        if (sub.equals(sup) || sup.equals("java/lang/Object")) {
            return true;
        }
        Info i = info(sub);
        if (i == null) {
            return false;
        }
        if (i.superName != null && isSubtype(i.superName, sup)) {
            return true;
        }
        for (String f : i.interfaces) {
            if (isSubtype(f, sup)) {
                return true;
            }
        }
        return false;
    }

    String commonSuper(String a, String b) {
        if (a.equals(b)) {
            return a;
        }
        Info ia = info(a);
        Info ib = info(b);
        if (ia == null || ib == null) {
            return tryJdk(a, b);
        }
        if (isInterface(a) || isInterface(b)) {
            return isSubtype(a, b) ? b : isSubtype(b, a) ? a : "java/lang/Object";
        }
        String c = a;
        while (c != null && !isSubtype(b, c)) {
            Info ci = info(c);
            c = ci == null ? null : ci.superName;
        }
        return c == null ? "java/lang/Object" : c;
    }

    private static String tryJdk(String a, String b) {
        try {
            Class<?> x = Class.forName(a.replace('/', '.'), false, Hierarchy.class.getClassLoader());
            Class<?> y = Class.forName(b.replace('/', '.'), false, Hierarchy.class.getClassLoader());
            if (x.isAssignableFrom(y)) {
                return a;
            }
            if (y.isAssignableFrom(x)) {
                return b;
            }
            if (x.isInterface() || y.isInterface()) {
                return "java/lang/Object";
            }
            do {
                x = x.getSuperclass();
            } while (!x.isAssignableFrom(y));
            return x.getName().replace('.', '/');
        } catch (ReflectiveOperationException | LinkageError e) {
            return "java/lang/Object";
        }
    }
}
