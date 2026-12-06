package dev.gaius.fabric;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.regex.Pattern;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.AnnotationNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldNode;
import org.objectweb.asm.tree.MethodNode;

/** Reads a mod's Mixin configs and classes into {@link Injection}s plus findings for what is unsupported. Static only. */
final class MixinReader {
    static final String MIXIN = "Lorg/spongepowered/asm/mixin/Mixin;";
    static final String INJECT = "Lorg/spongepowered/asm/mixin/injection/Inject;";
    static final String AT = "Lorg/spongepowered/asm/mixin/injection/At;";
    static final String ACCESSOR = "Lorg/spongepowered/asm/mixin/gen/Accessor;";
    static final String INVOKER = "Lorg/spongepowered/asm/mixin/gen/Invoker;";
    static final String MUTABLE = "Lorg/spongepowered/asm/mixin/Mutable;";
    static final String MODIFY_RETURN = "Lcom/llamalad7/mixinextras/injector/ModifyReturnValue;";
    static final String PKG = "Lorg/spongepowered/asm/mixin/";
    static final Pattern INTERMEDIARY = Pattern.compile("(class|method|field)_\\d+");

    /** Annotations that are harmless on the members we merge. */
    static final java.util.Set<String> IGNORED = java.util.Set.of(
        "Lorg/spongepowered/asm/mixin/Unique;", "Lorg/spongepowered/asm/mixin/Dynamic;",
        "Lorg/spongepowered/asm/mixin/Pseudo;", "Lorg/spongepowered/asm/mixin/gen/Accessor;",
        "Lorg/spongepowered/asm/mixin/Mutable;");

    final List<Finding> findings = new ArrayList<>();
    final List<Injection> injections = new ArrayList<>();
    /** mixin class internal name to its parsed class (kept for merging). */
    final Map<String, ClassNode> mixinNodes = new HashMap<>();
    final Map<String, ModJar> mixinOwners = new HashMap<>();
    /** classes that are accessor interfaces and must be shipped (annotation-stripped). */
    final List<String> accessorInterfaces = new ArrayList<>();
    final List<String> mixinClassNames = new ArrayList<>();
    int declCounter;

    void read(ModJar mod, int modIndex) {
        int cfgIndex = 0;
        for (String[] c : mod.mixinConfigs) {
            cfgIndex++;
            if (c[1].equals("server")) {
                continue;
            }
            if (c[0] == null) {
                err("bad-mixin-config", mod, "mixin entry without config name");
                continue;
            }
            byte[] cb = mod.entries.get(c[0]);
            if (cb == null) {
                err("mixin-config-missing", mod, "declared mixin config " + c[0] + " is not in the jar");
                continue;
            }
            Map<String, Object> cfg;
            try {
                cfg = Json.obj(Json.parse(new String(cb, StandardCharsets.UTF_8)));
            } catch (IllegalArgumentException e) {
                err("bad-mixin-config", mod, c[0] + ": " + e.getMessage());
                continue;
            }
            if (cfg == null) {
                err("bad-mixin-config", mod, c[0] + " is not an object");
                continue;
            }
            readConfig(mod, modIndex, cfgIndex, c[0], cfg);
        }
    }

    private void readConfig(ModJar mod, int modIndex, int cfgIndex, String path, Map<String, Object> cfg) {
        if (cfg.get("plugin") != null) {
            err("mixin-plugin", mod, path + " declares a Mixin plugin; plugin callbacks are unsupported in the first version");
            return;
        }
        String pkg = Json.str(cfg.get("package"));
        if (pkg == null) {
            err("bad-mixin-config", mod, path + ": missing package");
            return;
        }
        int priority = cfg.get("priority") instanceof Long ? ((Long) cfg.get("priority")).intValue() : 1000;
        Map<String, Map<String, String>> refmap = new HashMap<>();
        String refName = Json.str(cfg.get("refmap"));
        if (refName != null) {
            byte[] rb = mod.entries.get(refName);
            if (rb == null) {
                err("refmap-missing", mod, path + " names refmap " + refName + " which is not in the jar");
                return;
            }
            if (!loadRefmap(mod, refName, rb, refmap)) {
                return;
            }
        }
        List<String> classes = new ArrayList<>();
        for (String key : new String[] {"mixins", "client"}) {
            List<Object> l = Json.arr(cfg.get(key));
            if (l != null) {
                for (Object o : l) {
                    classes.add(String.valueOf(o));
                }
            }
        }
        for (String rel : classes) {
            String internal = (pkg + "." + rel).replace('.', '/');
            byte[] cb = mod.entries.get(internal + ".class");
            if (cb == null) {
                err("mixin-class-missing", mod, path + " lists " + internal.replace('/', '.') + " which is not in the jar");
                continue;
            }
            ClassNode cn = new ClassNode();
            new ClassReader(cb).accept(cn, ClassReader.SKIP_FRAMES);
            readMixinClass(mod, modIndex, cfgIndex, path, priority, refmap, cn);
        }
    }

    @SuppressWarnings("unchecked")
    private boolean loadRefmap(ModJar mod, String name, byte[] rb, Map<String, Map<String, String>> out) {
        Map<String, Object> r;
        try {
            r = Json.obj(Json.parse(new String(rb, StandardCharsets.UTF_8)));
        } catch (IllegalArgumentException e) {
            err("refmap-bad", mod, name + ": " + e.getMessage());
            return false;
        }
        if (r == null) {
            err("refmap-bad", mod, name + " is not an object");
            return false;
        }
        Map<String, Object> maps = Json.obj(r.get("mappings"));
        Map<String, Object> data = Json.obj(r.get("data"));
        if (maps == null && (data == null || data.isEmpty())) {
            err("refmap-bad", mod, name + " has neither mappings nor data");
            return false;
        }
        if (data != null) {
            for (String ns : data.keySet()) {
                if (!ns.equals("named:official") && !ns.equals("named:mojang")) {
                    err("refmap-namespace", mod, name + " carries namespace '" + ns
                        + "' (no mapping to the game's official names is available in this build)");
                    return false;
                }
            }
            Map<String, Object> d = Json.obj(data.get("named:official"));
            if (d == null) {
                d = Json.obj(data.get("named:mojang"));
            }
            if (d != null) {
                maps = d;
            }
        }
        if (maps != null) {
            for (Map.Entry<String, Object> e : maps.entrySet()) {
                Map<String, Object> m = Json.obj(e.getValue());
                if (m == null) {
                    err("refmap-bad", mod, name + ": entry for " + e.getKey() + " is not an object");
                    return false;
                }
                Map<String, String> mm = new HashMap<>();
                for (Map.Entry<String, Object> x : m.entrySet()) {
                    String v = Json.str(x.getValue());
                    if (v == null) {
                        err("refmap-bad", mod, name + ": non-string mapping for " + x.getKey());
                        return false;
                    }
                    if (INTERMEDIARY.matcher(v).find()) {
                        err("refmap-namespace", mod, name + " maps " + x.getKey() + " to intermediary name " + v
                            + "; only official names are resolvable in this build");
                        return false;
                    }
                    mm.put(x.getKey(), v);
                }
                out.put(e.getKey(), mm);
            }
        }
        return true;
    }

    private void readMixinClass(ModJar mod, int modIndex, int cfgIndex, String cfgPath, int cfgPriority,
                                Map<String, Map<String, String>> refmap, ClassNode cn) {
        AnnotationNode mixin = find(cn.invisibleAnnotations, MIXIN);
        if (mixin == null) {
            mixin = find(cn.visibleAnnotations, MIXIN);
        }
        if (mixin == null) {
            err("not-a-mixin", mod, cn.name + " is listed in " + cfgPath + " but has no @Mixin");
            return;
        }
        mixinNodes.put(cn.name, cn);
        mixinOwners.put(cn.name, mod);
        mixinClassNames.add(cn.name);
        List<String> targets = new ArrayList<>();
        int priority = cfgPriority;
        Map<String, Object> av = values(mixin);
        for (Object t : list(av.get("value"))) {
            targets.add(((Type) t).getInternalName());
        }
        for (Object t : list(av.get("targets"))) {
            targets.add(String.valueOf(t).replace('.', '/'));
        }
        if (av.get("priority") instanceof Integer) {
            priority = (Integer) av.get("priority");
        }
        if (targets.size() != 1) {
            err("mixin-targets", mod, cn.name + " must target exactly one class in the first version (has " + targets.size() + ")");
            return;
        }
        String target = targets.get(0);
        Map<String, String> rm = refmap.getOrDefault(cn.name, new HashMap<>());
        if ((cn.access & org.objectweb.asm.Opcodes.ACC_INTERFACE) != 0) {
            accessorInterfaces.add(cn.name);
        }
        for (FieldNode f : cn.fields) {
            List<AnnotationNode> anns = all(f.invisibleAnnotations, f.visibleAnnotations);
            for (AnnotationNode a : anns) {
                if (a.desc.startsWith(PKG) && !IGNORED.contains(a.desc)) {
                    err("unsupported-annotation", mod, cn.name + "." + f.name + " uses " + shortName(a.desc)
                        + " (field-level Mixin features such as @Shadow are unsupported in the first version)");
                }
            }
        }
        for (MethodNode m : cn.methods) {
            List<AnnotationNode> anns = all(m.invisibleAnnotations, m.visibleAnnotations);
            for (AnnotationNode a : anns) {
                String d = a.desc;
                if (d.equals(INJECT)) {
                    readInject(mod, modIndex, cfgIndex, cfgPath, priority, rm, cn, m, a, target);
                } else if (d.equals(MODIFY_RETURN)) {
                    readModify(mod, modIndex, cfgIndex, cfgPath, priority, rm, cn, m, a, target);
                } else if (d.equals(ACCESSOR)) {
                    readAccessor(mod, modIndex, cfgIndex, cfgPath, priority, rm, cn, m, a, target);
                } else if (d.equals(INVOKER)) {
                    readInvoker(mod, modIndex, cfgIndex, cfgPath, priority, rm, cn, m, a, target);
                } else if (d.startsWith(PKG) && !IGNORED.contains(d)) {
                    err("unsupported-annotation", mod, cn.name + "." + m.name + m.desc + " uses " + shortName(d)
                        + " (not in the first-version injection set: Inject HEAD/RETURN, Accessor, ModifyReturnValue)");
                } else if (d.startsWith("Lcom/llamalad7/mixinextras/")) {
                    err("unsupported-annotation", mod, cn.name + "." + m.name + m.desc + " uses " + shortName(d)
                        + " (MixinExtras: only ModifyReturnValue is supported)");
                }
            }
        }
    }

    private static String shortName(String desc) {
        return "@" + desc.substring(desc.lastIndexOf('/') + 1, desc.length() - 1);
    }

    private Injection base(ModJar mod, int modIndex, int cfgIndex, String cfgPath, int priority, ClassNode cn,
                           MethodNode m, String target) {
        Injection i = new Injection();
        i.mod = mod;
        i.modIndex = modIndex;
        i.configIndex = cfgIndex;
        i.configPath = cfgPath;
        i.priority = priority;
        i.mixinClass = cn.name;
        i.targetClass = target;
        i.handlerName = m.name;
        i.handlerDesc = m.desc;
        i.handlerStatic = (m.access & org.objectweb.asm.Opcodes.ACC_STATIC) != 0;
        i.declIndex = declCounter++;
        return i;
    }

    private void readInject(ModJar mod, int modIndex, int cfgIndex, String cfgPath, int priority,
                            Map<String, String> rm, ClassNode cn, MethodNode m, AnnotationNode a, String target) {
        Map<String, Object> v = values(a);
        for (String k : v.keySet()) {
            if (!java.util.Set.of("method", "at", "cancellable", "require", "remap", "id").contains(k)) {
                err("unsupported-injector-option", mod, cn.name + "." + m.name + " @Inject option '" + k
                    + "' (locals, slice, expect, allow, constraints are unsupported in the first version)");
                return;
            }
        }
        boolean cancellable = Boolean.TRUE.equals(v.get("cancellable"));
        boolean optional = v.get("require") instanceof Integer && ((Integer) v.get("require")) == 0;
        List<Object> methods = list(v.get("method"));
        List<Object> ats = list(v.get("at"));
        if (methods.isEmpty() || ats.isEmpty()) {
            err("bad-injector", mod, cn.name + "." + m.name + " @Inject needs method and at");
            return;
        }
        for (Object atObj : ats) {
            AnnotationNode at = (AnnotationNode) atObj;
            Injection.Kind kind = atKind(mod, cn, m, at);
            if (kind == null) {
                continue;
            }
            for (Object sel : methods) {
                Injection i = base(mod, modIndex, cfgIndex, cfgPath, priority, cn, m, target);
                i.kind = kind;
                i.cancellable = cancellable;
                i.optional = optional;
                setSelector(i, String.valueOf(sel), rm);
                injections.add(i);
            }
        }
    }

    private Injection.Kind atKind(ModJar mod, ClassNode cn, MethodNode m, AnnotationNode at) {
        Map<String, Object> v = values(at);
        for (String k : v.keySet()) {
            if (!k.equals("value")) {
                err("unsupported-at-option", mod, cn.name + "." + m.name + " @At option '" + k
                    + "' (shift, ordinal, opcode, target, args, slice are unsupported; only plain HEAD/RETURN)");
                return null;
            }
        }
        String val = String.valueOf(v.get("value"));
        switch (val) {
            case "HEAD": return Injection.Kind.INJECT_HEAD;
            case "RETURN": return Injection.Kind.INJECT_RETURN;
            default:
                err("unsupported-at", mod, cn.name + "." + m.name + " @At(\"" + val + "\") is not supported (HEAD, RETURN only)");
                return null;
        }
    }

    private void readModify(ModJar mod, int modIndex, int cfgIndex, String cfgPath, int priority,
                            Map<String, String> rm, ClassNode cn, MethodNode m, AnnotationNode a, String target) {
        Map<String, Object> v = values(a);
        for (String k : v.keySet()) {
            if (!java.util.Set.of("method", "at", "remap", "require").contains(k)) {
                err("unsupported-injector-option", mod, cn.name + "." + m.name + " @ModifyReturnValue option '" + k + "'");
                return;
            }
        }
        List<Object> methods = list(v.get("method"));
        List<Object> ats = list(v.get("at"));
        for (Object atObj : ats) {
            AnnotationNode at = (AnnotationNode) atObj;
            Injection.Kind k = atKind(mod, cn, m, at);
            if (k == null) {
                continue;
            }
            if (k != Injection.Kind.INJECT_RETURN) {
                err("unsupported-at", mod, cn.name + "." + m.name + " @ModifyReturnValue supports at RETURN only");
                continue;
            }
            for (Object sel : methods) {
                Injection i = base(mod, modIndex, cfgIndex, cfgPath, priority, cn, m, target);
                i.kind = Injection.Kind.MODIFY_RETURN;
                i.optional = v.get("require") instanceof Integer && ((Integer) v.get("require")) == 0;
                setSelector(i, String.valueOf(sel), rm);
                injections.add(i);
            }
        }
        if (ats.isEmpty() || methods.isEmpty()) {
            err("bad-injector", mod, cn.name + "." + m.name + " @ModifyReturnValue needs method and at");
        }
    }

    private void readAccessor(ModJar mod, int modIndex, int cfgIndex, String cfgPath, int priority,
                              Map<String, String> rm, ClassNode cn, MethodNode m, AnnotationNode a, String target) {
        Map<String, Object> v = values(a);
        String field = v.get("value") instanceof String ? (String) v.get("value") : null;
        if (field == null) {
            String n = m.name;
            if (n.startsWith("get") || n.startsWith("set")) {
                field = Character.toLowerCase(n.charAt(3)) + n.substring(4);
            } else if (n.startsWith("is")) {
                field = Character.toLowerCase(n.charAt(2)) + n.substring(3);
            } else {
                err("accessor-name", mod, cn.name + "." + m.name + " cannot derive a field name; give @Accessor(\"field\")");
                return;
            }
        }
        Injection i = base(mod, modIndex, cfgIndex, cfgPath, priority, cn, m, target);
        Type[] args = Type.getArgumentTypes(m.desc);
        Type ret = Type.getReturnType(m.desc);
        if (args.length == 0 && ret.getSort() != Type.VOID) {
            i.kind = Injection.Kind.ACCESSOR_GET;
        } else if (args.length == 1 && ret.getSort() == Type.VOID) {
            i.kind = Injection.Kind.ACCESSOR_SET;
        } else {
            err("accessor-shape", mod, cn.name + "." + m.name + m.desc + " is neither a getter nor a setter");
            return;
        }
        if ((cn.access & org.objectweb.asm.Opcodes.ACC_INTERFACE) == 0) {
            err("accessor-not-interface", mod, cn.name + "." + m.name + " @Accessor outside an interface mixin is unsupported");
            return;
        }
        String mapped = rm.get(field);
        i.declaredSelector = field;
        i.refmapNote = mapped == null ? "" : "refmap " + field + " -> " + mapped;
        i.field = mapped == null ? field : mapped;
        i.selector = i.field;
        i.mutable = find(all(m.visibleAnnotations, m.invisibleAnnotations), MUTABLE) != null;
        injections.add(i);
    }

    private void readInvoker(ModJar mod, int modIndex, int cfgIndex, String cfgPath, int priority,
                             Map<String, String> rm, ClassNode cn, MethodNode m, AnnotationNode a, String target) {
        if ((cn.access & org.objectweb.asm.Opcodes.ACC_INTERFACE) == 0) {
            err("invoker-not-interface", mod, cn.name + "." + m.name + " @Invoker outside an interface mixin is unsupported");
            return;
        }
        Map<String, Object> v = values(a);
        String name = v.get("value") instanceof String ? (String) v.get("value") : null;
        if (name == null) {
            String n = m.name;
            if (n.startsWith("invoke") || n.startsWith("call")) {
                String r = n.substring(n.startsWith("invoke") ? 6 : 4);
                name = r.isEmpty() ? null : Character.toLowerCase(r.charAt(0)) + r.substring(1);
            }
            if (name == null) {
                err("invoker-name", mod, cn.name + "." + m.name + " cannot derive the target method; give @Invoker(\"name\")");
                return;
            }
        }
        Injection i = base(mod, modIndex, cfgIndex, cfgPath, priority, cn, m, target);
        i.kind = Injection.Kind.INVOKER;
        String mapped = rm.get(name);
        i.declaredSelector = name;
        i.refmapNote = mapped == null ? "" : "refmap " + name + " -> " + mapped;
        i.selector = mapped == null ? name : mapped;
        injections.add(i);
    }

    private void setSelector(Injection i, String declared, Map<String, String> rm) {
        i.declaredSelector = declared;
        String mapped = rm.get(declared);
        i.selector = mapped == null ? declared : mapped;
        i.refmapNote = mapped == null ? "" : "refmap " + declared + " -> " + mapped;
    }

    // ---- annotation helpers ----
    static AnnotationNode find(List<AnnotationNode> l, String desc) {
        if (l != null) {
            for (AnnotationNode a : l) {
                if (a.desc.equals(desc)) {
                    return a;
                }
            }
        }
        return null;
    }

    static List<AnnotationNode> all(List<AnnotationNode> a, List<AnnotationNode> b) {
        List<AnnotationNode> r = new ArrayList<>();
        if (a != null) {
            r.addAll(a);
        }
        if (b != null) {
            r.addAll(b);
        }
        return r;
    }

    static Map<String, Object> values(AnnotationNode a) {
        Map<String, Object> m = new java.util.LinkedHashMap<>();
        if (a.values != null) {
            for (int i = 0; i + 1 < a.values.size(); i += 2) {
                m.put((String) a.values.get(i), a.values.get(i + 1));
            }
        }
        return m;
    }

    @SuppressWarnings("unchecked")
    static List<Object> list(Object o) {
        if (o == null) {
            return new ArrayList<>();
        }
        if (o instanceof List) {
            return (List<Object>) o;
        }
        List<Object> l = new ArrayList<>();
        l.add(o);
        return l;
    }

    private void err(String code, ModJar mod, String msg) {
        findings.add(new Finding(Finding.Sev.ERROR, code, mod.id, msg));
    }
}
