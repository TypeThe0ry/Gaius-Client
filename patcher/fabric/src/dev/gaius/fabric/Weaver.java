package dev.gaius.fabric;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.TreeSet;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.FieldNode;
import org.objectweb.asm.tree.InsnList;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.tree.IntInsnNode;
import org.objectweb.asm.tree.JumpInsnNode;
import org.objectweb.asm.tree.LabelNode;
import org.objectweb.asm.tree.LdcInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.TypeInsnNode;
import org.objectweb.asm.tree.VarInsnNode;

/**
 * Applies the resolved injections to the (already Gaius-patched) client classes.
 * Handlers are made static (first parameter: the target object) and shipped in a copy of the mixin class; the target
 * method gets one static call per site, preceded by a one-line hit counter for the "behaviour verified" state.
 */
final class Weaver implements Opcodes {
    static final String RT = "dev/gaius/fabric/rt/Rt";
    static final String BOOT = "dev/gaius/fabric/rt/Boot";
    static final String JS = "dev/gaius/fabric/rt/Js";
    static final String CI = "org/spongepowered/asm/mixin/injection/callback/CallbackInfo";
    static final String CIR = "org/spongepowered/asm/mixin/injection/callback/CallbackInfoReturnable";
    static final String[] SHIMS = {
        CI, CIR, "net/fabricmc/api/ModInitializer", "net/fabricmc/api/ClientModInitializer", RT, JS};

    final Profile profile;
    final ModSet mods;
    final MixinReader reader;
    final Map<String, byte[]> game;
    final List<Finding> findings = new ArrayList<>();
    final Hierarchy hier = new Hierarchy();
    /** woven output: internal name to bytes, only classes that changed or were added. */
    final Map<String, byte[]> out = new TreeMap<>();
    final Map<String, ClassNode> targets = new HashMap<>();
    /** class names provided by the game's library jars (guava, fastutil, slf4j ...): names only, never woven. */
    final java.util.Set<String> libNames = new java.util.HashSet<>();
    java.nio.file.Path gameJar;
    java.nio.file.Path apiSource;
    final List<java.nio.file.Path> libPaths = new ArrayList<>();
    /** compiled Fabric API subset classes (name to bytes), filled by compileApi() when a mod uses that API. */
    final Map<String, byte[]> api = new TreeMap<>();
    boolean usesApi;
    int sites;
    final List<String> siteLabels = new ArrayList<>();
    boolean safeMode;

    Weaver(Profile profile, ModSet mods, MixinReader reader, Map<String, byte[]> game) {
        this.profile = profile;
        this.mods = mods;
        this.reader = reader;
        this.game = game;
    }

    void addLibrary(java.nio.file.Path p) throws IOException {
        if (java.nio.file.Files.isDirectory(p)) {
            try (java.util.stream.Stream<java.nio.file.Path> st = java.nio.file.Files.walk(p)) {
                for (java.nio.file.Path j : (Iterable<java.nio.file.Path>) st.filter(x -> x.toString().endsWith(".jar"))
                    .sorted()::iterator) {
                    addLibrary(j);
                }
            }
            return;
        }
        libPaths.add(p);
        try (java.util.zip.ZipFile z = new java.util.zip.ZipFile(p.toFile())) {
            for (java.util.Enumeration<? extends java.util.zip.ZipEntry> e = z.entries(); e.hasMoreElements();) {
                String n = e.nextElement().getName();
                if (n.endsWith(".class")) {
                    libNames.add(n.substring(0, n.length() - 6));
                }
            }
        }
    }

    static byte[] shimBytes(String name) throws IOException {
        try (InputStream in = Weaver.class.getClassLoader().getResourceAsStream(name + ".class")) {
            if (in == null) {
                throw new IOException("runtime shim missing from the tool: " + name);
            }
            ByteArrayOutputStream b = new ByteArrayOutputStream();
            in.transferTo(b);
            return b.toByteArray();
        }
    }

    private void err(String code, ModJar m, String msg) {
        findings.add(new Finding(Finding.Sev.ERROR, code, m == null ? null : m.id, msg));
    }

    private void warn(String code, ModJar m, String msg) {
        findings.add(new Finding(Finding.Sev.WARN, code, m == null ? null : m.id, msg));
    }

    private void info(String code, ModJar m, String msg) {
        findings.add(new Finding(Finding.Sev.INFO, code, m == null ? null : m.id, msg));
    }

    // ------------------------------------------------------------------ resolution

    private ClassNode target(String name) {
        ClassNode cn = targets.get(name);
        if (cn == null) {
            byte[] b = game.get(name);
            if (b == null) {
                return null;
            }
            cn = new ClassNode();
            new ClassReader(b).accept(cn, ClassReader.EXPAND_FRAMES);
            targets.put(name, cn);
        }
        return cn;
    }

    /** Selector forms: "name", "name(desc)ret", "Lowner;name(desc)ret", "owner.name(desc)ret". */
    static String[] splitSelector(String sel) {
        String s = sel;
        String owner = null;
        if (s.startsWith("L") && s.indexOf(';') > 0 && s.indexOf('(') > s.indexOf(';')) {
            owner = s.substring(1, s.indexOf(';'));
            s = s.substring(s.indexOf(';') + 1);
        }
        int p = s.indexOf('(');
        String name = p < 0 ? s : s.substring(0, p);
        String desc = p < 0 ? null : s.substring(p);
        return new String[] {owner, name, desc};
    }

    /** Resolve every injection against the game classes; counts hits; reports misses and ambiguities. */
    void resolve() {
        for (Injection i : reader.injections) {
            ClassNode cn = target(i.targetClass);
            if (cn == null) {
                i.hits = 0;
                finish(i, "target class " + i.targetClass + " does not exist in the " + profile.name + " input");
                continue;
            }
            if (i.kind == Injection.Kind.ACCESSOR_GET || i.kind == Injection.Kind.ACCESSOR_SET) {
                resolveAccessor(i, cn);
                continue;
            }
            String[] sel = splitSelector(i.selector);
            if (i.kind == Injection.Kind.INVOKER && sel[2] == null) {
                sel[2] = i.handlerDesc;      // the invoker's own descriptor names the target overload
            }
            List<MethodNode> found = new ArrayList<>();
            for (MethodNode m : cn.methods) {
                if (m.name.equals(sel[1]) && (sel[2] == null || m.desc.equals(sel[2]))
                    && (m.access & (ACC_ABSTRACT | ACC_NATIVE)) == 0) {
                    found.add(m);
                }
            }
            if (found.isEmpty()) {
                i.hits = 0;
                finish(i, "no method " + sel[1] + (sel[2] == null ? "" : sel[2]) + " in " + i.targetClass);
                continue;
            }
            if (found.size() > 1) {
                i.hits = 0;
                StringBuilder b = new StringBuilder();
                for (MethodNode m : found) {
                    b.append(' ').append(m.name).append(m.desc);
                }
                finish(i, "ambiguous selector " + i.selector + " in " + i.targetClass + ", candidates:" + b
                    + "; give the full descriptor");
                continue;
            }
            MethodNode m = found.get(0);
            i.resolvedMethod = m.name + m.desc;
            if (i.kind == Injection.Kind.INVOKER) {
                if (m.name.equals("<init>") || m.name.equals("<clinit>")) {
                    err("unsupported-site", i.mod, i.label() + ": @Invoker on a constructor is not supported");
                    i.hits = 0;
                } else {
                    i.hits = 1;
                }
                continue;
            }
            if (!validateHandler(i, cn, m)) {
                i.hits = 0;
                continue;
            }
            int hits = 0;
            if (i.kind == Injection.Kind.INJECT_HEAD) {
                hits = 1;
                if (m.name.equals("<init>")) {
                    err("unsupported-site", i.mod, i.label() + ": @At(HEAD) on a constructor is not supported");
                    hits = 0;
                }
            } else {
                for (AbstractInsnNode n = m.instructions.getFirst(); n != null; n = n.getNext()) {
                    if (n.getOpcode() >= IRETURN && n.getOpcode() <= RETURN) {
                        hits++;
                    }
                }
            }
            i.hits = hits;
            if (hits == 0 && i.kind != Injection.Kind.INJECT_HEAD) {
                finish(i, "method " + i.resolvedMethod + " has no return instruction");
            }
        }
        checkConflicts();
    }

    private void finish(Injection i, String why) {
        Finding.Sev sev = i.optional ? Finding.Sev.WARN : Finding.Sev.ERROR;
        findings.add(new Finding(sev, "no-injection-hit", i.mod.id, i.label() + " " + i.kindName() + " target="
            + i.targetClass + " selector=" + i.selector + " hits=0: " + why));
    }

    private void resolveAccessor(Injection i, ClassNode cn) {
        FieldNode f = null;
        for (FieldNode x : cn.fields) {
            if (x.name.equals(i.field)) {
                f = x;
            }
        }
        if (f == null) {
            finish(i, "no field " + i.field + " in " + i.targetClass);
            return;
        }
        Type want = i.kind == Injection.Kind.ACCESSOR_GET ? Type.getReturnType(i.handlerDesc)
            : Type.getArgumentTypes(i.handlerDesc)[0];
        if (!Type.getType(f.desc).equals(want)) {
            err("accessor-type", i.mod, i.label() + " expects " + want + " but " + i.targetClass + "." + f.name
                + " is " + f.desc);
            return;
        }
        if (i.kind == Injection.Kind.ACCESSOR_SET && (f.access & ACC_FINAL) != 0 && !i.mutable) {
            err("accessor-final", i.mod, i.label() + " writes final field " + i.targetClass + "." + f.name);
            return;
        }
        i.resolvedMethod = f.name + ":" + f.desc;
        i.hits = 1;
    }

    private boolean validateHandler(Injection i, ClassNode target, MethodNode tm) {
        Type[] ha = Type.getArgumentTypes(i.handlerDesc);
        Type[] ta = Type.getArgumentTypes(tm.desc);
        Type tr = Type.getReturnType(tm.desc);
        List<Type> want = new ArrayList<>();
        if (i.kind == Injection.Kind.MODIFY_RETURN) {
            want.add(tr);
            for (Type t : ta) {
                want.add(t);
            }
            Type hr = Type.getReturnType(i.handlerDesc);
            if (!hr.equals(tr)) {
                err("handler-signature", i.mod, i.label() + " must return " + tr + " to modify " + tm.name + tm.desc);
                return false;
            }
            if (tr.getSort() == Type.VOID) {
                err("handler-signature", i.mod, i.label() + " @ModifyReturnValue on a void method");
                return false;
            }
        } else {
            for (Type t : ta) {
                want.add(t);
            }
            want.add(Type.getObjectType(tr.getSort() == Type.VOID ? CI : CIR));
            if (Type.getReturnType(i.handlerDesc).getSort() != Type.VOID) {
                err("handler-signature", i.mod, i.label() + " @Inject handlers return void");
                return false;
            }
        }
        boolean exact = ha.length == want.size();
        for (int k = 0; exact && k < ha.length; k++) {
            exact = ha[k].equals(want.get(k));
        }
        if (!exact) {
            err("handler-signature", i.mod, i.label() + " has parameters " + java.util.Arrays.toString(ha)
                + " but target " + tm.name + tm.desc + " needs " + want
                + " (captured locals and extra arguments are not supported)");
            return false;
        }
        return true;
    }

    private void checkConflicts() {
        Map<String, List<Injection>> byPoint = new TreeMap<>();
        for (Injection i : reader.injections) {
            String wp = i.hits > 0 ? i.writePoint() : null;
            if (wp != null) {
                byPoint.computeIfAbsent(wp, k -> new ArrayList<>()).add(i);
            }
        }
        for (Map.Entry<String, List<Injection>> e : byPoint.entrySet()) {
            List<Injection> l = e.getValue();
            if (l.size() < 2) {
                continue;
            }
            boolean allReturnChain = true;
            for (Injection i : l) {
                allReturnChain &= i.kind == Injection.Kind.MODIFY_RETURN;
            }
            Injection a = l.get(0);
            Injection b = l.get(1);
            String hint = a.priority == b.priority
                ? "give them different priorities in their mixin configs"
                : "the lower priority number runs first, " + (a.priority < b.priority ? a.label() : b.label());
            if (allReturnChain) {
                warn("modify-chain", null, "mods " + a.mod.id + " and " + b.mod.id + " both modify " + e.getKey()
                    + " (" + a.label() + ", " + b.label() + "); they are applied in sequence, " + hint);
            } else {
                err("write-point-conflict", null, "mods " + a.mod.id + " and " + b.mod.id + " both write "
                    + e.getKey() + " (" + a.label() + " and " + b.label() + "); " + hint);
            }
        }
    }

    // ------------------------------------------------------------------ preflight of mod code

    /** Reject mod classes that reference APIs the weaver does not provide, before any build time is spent. */
    void checkModCode() {
        TreeSet<String> provided = new TreeSet<>(java.util.List.of(SHIMS));
        Map<String, byte[]> modClasses = new TreeMap<>();
        for (ModJar m : mods.ordered) {
            for (Map.Entry<String, byte[]> e : m.classes().entrySet()) {
                byte[] prev = modClasses.put(e.getKey(), e.getValue());
                if (prev != null && !java.util.Arrays.equals(prev, e.getValue())) {
                    err("duplicate-class", m, "class " + e.getKey() + " is supplied by two mods with different bytes");
                }
                if (game.containsKey(e.getKey())) {
                    err("class-collision", m, "class " + e.getKey() + " would replace a game class");
                }
            }
        }
        hier.addAll(game);
        hier.addAll(modClasses);
        for (String s : SHIMS) {
            try {
                hier.addAll(Map.of(s, shimBytes(s)));
            } catch (IOException e) {
                err("tool-incomplete", null, e.getMessage());
            }
        }
        TreeSet<String> reportedApi = new TreeSet<>();
        for (ModJar m : mods.ordered) {
            for (Map.Entry<String, List<String>> ep : m.entrypoints.entrySet()) {
                if (!ep.getKey().equals("main") && !ep.getKey().equals("client") && !ep.getKey().equals("server")) {
                    for (String c : ep.getValue()) {
                        ignoredClasses.add(c.replace('.', '/'));
                    }
                    info("entrypoint-ignored", m, "entrypoint kind \"" + ep.getKey() + "\" belongs to a mod that is not part of "
                        + "this build; " + ep.getValue() + " is left out");
                }
            }
        }
        if (apiSource != null) {
            try {
                if (modsReferenceApi(modClasses)) {
                    compileApi();
                }
            } catch (IOException ex) {
                err("api-compile", null, ex.getMessage());
            }
        }
        for (String n : api.keySet()) {
            provided.add(n);
        }
        for (ModJar m : mods.ordered) {
            for (Map.Entry<String, byte[]> e : m.classes().entrySet()) {
                if (reader.mixinNodes.containsKey(e.getKey()) || ignoredClasses.contains(e.getKey())) {
                    continue;
                }
                ClassNode cn = new ClassNode();
                new ClassReader(e.getValue()).accept(cn, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
                for (String ref : refs(cn)) {
                    boolean api = ref.startsWith("net/fabricmc/") || ref.startsWith("org/spongepowered/")
                        || ref.startsWith("com/llamalad7/") || ref.startsWith("net/minecraft/fabric");
                    if (api && !provided.contains(ref)) {
                        if (reportedApi.add(m.id + "|" + ref)) {
                            err("unsupported-api", m, e.getKey() + " uses " + ref
                                + " which Gaius does not provide in milestone 1 (Fabric API modules are not available)");
                        }
                    } else if (!api && !jdk(ref) && !hier.has(ref) && !game.containsKey(ref) && !libNames.contains(ref)) {
                        if (reportedApi.add(m.id + "|" + ref)) {
                            err("unresolved-class", m, e.getKey() + " references " + ref + " which is neither in the "
                                + profile.name + " input, the mod set nor the JDK");
                        }
                    }
                }
            }
        }
    }

    final java.util.Set<String> ignoredClasses = new java.util.HashSet<>();
    final java.util.Set<String> apiRefs = new TreeSet<>();

    private static boolean apiName(String r) {
        return r.startsWith("net/fabricmc/fabric/api/") || r.startsWith("net/fabricmc/loader/api/")
            || r.equals("net/fabricmc/api/EnvType") || r.equals("net/fabricmc/api/Environment");
    }

    private boolean modsReferenceApi(Map<String, byte[]> modClasses) {
        for (Map.Entry<String, byte[]> e : modClasses.entrySet()) {
            if (reader.mixinNodes.containsKey(e.getKey()) || ignoredClasses.contains(e.getKey())) {
                continue;
            }
            ClassNode cn = new ClassNode();
            new ClassReader(e.getValue()).accept(cn, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
            for (String r : refs(cn)) {
                if (apiName(r)) {
                    apiRefs.add(r);
                }
            }
        }
        usesApi = !apiRefs.isEmpty();
        return usesApi;
    }

    /** Compile the bundled Fabric API subset against this game version's jar; deterministic, no network. */
    private void compileApi() throws IOException {
        javax.tools.JavaCompiler jc = javax.tools.ToolProvider.getSystemJavaCompiler();
        if (jc == null) {
            throw new IOException("the Fabric API subset needs a JDK (javac) to compile against the game jar");
        }
        java.nio.file.Path tmp = java.nio.file.Files.createTempDirectory("gaius-fabric-api");
        List<String> files = new ArrayList<>();
        java.nio.file.Path overlay = apiSource.resolve("overlay").resolve(profile.name);
        if (!java.nio.file.Files.isDirectory(overlay)) {
            throw new IOException("the Fabric API subset has no source overlay for profile " + profile.name);
        }
        for (java.nio.file.Path root : new java.nio.file.Path[] {apiSource.resolve("src"), overlay}) {
            try (java.util.stream.Stream<java.nio.file.Path> st = java.nio.file.Files.walk(root)) {
                for (java.nio.file.Path p : (Iterable<java.nio.file.Path>) st.filter(x -> x.toString().endsWith(".java")).sorted()::iterator) {
                    files.add(p.toString());
                }
            }
        }
        StringBuilder cp = new StringBuilder(gameJar.toString());
        for (java.nio.file.Path l : libPaths) {
            cp.append(java.io.File.pathSeparator).append(l);
        }
        cp.append(java.io.File.pathSeparator).append(System.getProperty("java.class.path"));
        List<String> opts = new ArrayList<>(List.of("-d", tmp.toString(), "-cp", cp.toString(), "-proc:none", "-nowarn",
            "--release", "21", "-g:none"));
        opts.addAll(files);
        java.io.StringWriter log = new java.io.StringWriter();
        boolean ok = jc.run(null, null, new java.io.PrintStream(new java.io.OutputStream() {
            @Override
            public void write(int b) {
                log.write(b);
            }
        }), opts.toArray(new String[0])) == 0;
        if (!ok) {
            throw new IOException("the Fabric API subset does not compile against " + profile.name + ": " + log);
        }
        try (java.util.stream.Stream<java.nio.file.Path> st = java.nio.file.Files.walk(tmp)) {
            for (java.nio.file.Path p : (Iterable<java.nio.file.Path>) st.filter(x -> x.toString().endsWith(".class")).sorted()::iterator) {
                String n = tmp.relativize(p).toString().replace('\\', '/');
                api.put(n.substring(0, n.length() - 6), java.nio.file.Files.readAllBytes(p));
            }
        }
        hier.addAll(api);
    }

    private static final String HOOKS = "dev/gaius/fabric/api/Hooks";
    private static final String SCREEN = "net/minecraft/client/gui/screens/Screen";

    private boolean uses(String cls) {
        for (String r : apiRefs) {
            if (r.startsWith(cls)) {
                return true;
            }
        }
        return false;
    }

    /** Insert hook calls at the head and/or returns of one game method; argc 0 passes only this, -1 passes this and all arguments. */
    private void hookMethod(String cls, String name, String desc, boolean head, boolean ret, String hook, String hookDesc, boolean args) {
        hookMethod(cls, name, desc, head, ret, hook, hookDesc, args, HOOKS);
    }

    private void hookMethod(String cls, String name, String desc, boolean head, boolean ret, String hook, String hookDesc, boolean args,
                            String owner) {
        ClassNode cn = target(cls);
        MethodNode m = null;
        if (cn != null) {
            for (MethodNode x : cn.methods) {
                if (x.name.equals(name) && x.desc.equals(desc)) {
                    m = x;
                }
            }
        }
        if (m == null) {
            err("platform-hook-missing", null, "the Fabric API hook " + hook + " needs " + cls + "." + name + desc
                + " which does not exist in " + profile.name);
            return;
        }
        if (head) {
            InsnList c = new InsnList();
            c.add(new VarInsnNode(ALOAD, 0));
            if (args) {
                int slot = 1;
                for (Type t : Type.getArgumentTypes(desc)) {
                    c.add(new VarInsnNode(t.getOpcode(ILOAD), slot));
                    slot += t.getSize();
                }
            }
            c.add(new MethodInsnNode(INVOKESTATIC, owner, hook, hookDesc, false));
            m.instructions.insert(c);
        }
        if (ret) {
            for (AbstractInsnNode n = m.instructions.getFirst(); n != null; ) {
                AbstractInsnNode next = n.getNext();
                if (n.getOpcode() == RETURN) {
                    InsnList c = new InsnList();
                    c.add(new VarInsnNode(ALOAD, 0));
                    if (args) {
                        int slot = 1;
                        for (Type t : Type.getArgumentTypes(desc)) {
                            c.add(new VarInsnNode(t.getOpcode(ILOAD), slot));
                            slot += t.getSize();
                        }
                    }
                    c.add(new MethodInsnNode(INVOKESTATIC, owner, hook, hookDesc, false));
                    m.instructions.insertBefore(n, c);
                }
                n = next;
            }
        }
        m.maxStack = Math.max(m.maxStack, 8);
        info("platform-hook", null, hook + " at " + cls + "." + name + desc);
    }

    /** Replace every call of a Screen method inside one class by the matching static hook, which still makes the call. */
    private void redirect(String inClass, String owner, String name, String desc, String hook) {
        ClassNode cn = target(inClass);
        int n = 0;
        if (cn != null) {
            for (MethodNode m : cn.methods) {
                for (AbstractInsnNode x = m.instructions.getFirst(); x != null; x = x.getNext()) {
                    if (x instanceof MethodInsnNode) {
                        MethodInsnNode mi = (MethodInsnNode) x;
                        if (mi.owner.equals(owner) && mi.name.equals(name) && mi.desc.equals(desc)
                            && mi.getOpcode() == INVOKEVIRTUAL) {
                            mi.setOpcode(INVOKESTATIC);
                            mi.owner = HOOKS;
                            mi.name = hook;
                            mi.desc = "(L" + owner + ";" + desc.substring(1);
                            mi.itf = false;
                            n++;
                        }
                    }
                }
                m.maxStack = Math.max(m.maxStack, 12);
            }
        }
        if (n == 0) {
            err("platform-hook-missing", null, "the Fabric API hook " + hook + " found no call of " + owner + "." + name + desc
                + " in " + inClass);
        } else {
            info("platform-hook", null, hook + " wraps " + n + " call(s) of " + owner + "." + name + " in " + inClass);
        }
    }

    /** Options.keyMappings is final: drop the modifier and add the setter the key helper calls. */
    private void addOptionsAccess() {
        ClassNode cn = target("net/minecraft/client/Options");
        FieldNode f = null;
        if (cn != null) {
            for (FieldNode x : cn.fields) {
                if (x.name.equals("keyMappings") && x.desc.equals("[Lnet/minecraft/client/KeyMapping;")) {
                    f = x;
                }
            }
        }
        if (f == null) {
            err("platform-hook-missing", null, "Options.keyMappings does not exist in " + profile.name);
            return;
        }
        f.access &= ~ACC_FINAL;
        cn.interfaces.add("dev/gaius/fabric/api/OptionsAccess");
        MethodNode m = new MethodNode(ACC_PUBLIC, "gaius$setKeyMappings", "([Lnet/minecraft/client/KeyMapping;)V", null, null);
        m.instructions.add(new VarInsnNode(ALOAD, 0));
        m.instructions.add(new VarInsnNode(ALOAD, 1));
        m.instructions.add(new FieldInsnNode(PUTFIELD, cn.name, "keyMappings", f.desc));
        m.instructions.add(new InsnNode(RETURN));
        m.maxStack = 2;
        m.maxLocals = 2;
        cn.methods.add(m);
        info("platform-hook", null, "Options.keyMappings made writable for the key mapping helpers");
    }

    private void applyPlatformHooks() {
        if (!usesApi) {
            return;
        }
        String mc = "net/minecraft/client/Minecraft";
        String mcT = "(Lnet/minecraft/client/Minecraft;)V";
        if (uses("net/fabricmc/fabric/api/client/event/lifecycle/v1/ClientTickEvents")) {
            hookMethod(mc, "tick", "()V", true, false, "startClientTick", mcT, false);
            hookMethod(mc, "tick", "()V", false, true, "endClientTick", mcT, false);
            hookMethod("net/minecraft/client/multiplayer/ClientLevel", "tick", "(Ljava/util/function/BooleanSupplier;)V", true, false,
                "startWorldTick", "(Lnet/minecraft/client/multiplayer/ClientLevel;)V", false);
            hookMethod("net/minecraft/client/multiplayer/ClientLevel", "tick", "(Ljava/util/function/BooleanSupplier;)V", false, true,
                "endWorldTick", "(Lnet/minecraft/client/multiplayer/ClientLevel;)V", false);
        }
        if (uses("net/fabricmc/fabric/api/client/rendering/v1/hud/")) {
            if (api.containsKey("dev/gaius/fabric/api/HudHooks")) {
                hookMethod("net/minecraft/client/gui/Hud", "extractRenderState",
                    "(Lnet/minecraft/client/gui/GuiGraphicsExtractor;Lnet/minecraft/client/DeltaTracker;)V", false, true, "hudRender",
                    "(Lnet/minecraft/client/gui/Hud;Lnet/minecraft/client/gui/GuiGraphicsExtractor;Lnet/minecraft/client/DeltaTracker;)V",
                    true, "dev/gaius/fabric/api/HudHooks");
            } else {
                err("platform-hook-missing", null, "the HUD element API is not available for profile " + profile.name);
            }
        }
        if (uses("net/fabricmc/fabric/api/client/keybinding/") || uses("net/fabricmc/fabric/api/client/keymapping/")) {
            addOptionsAccess();
        }
        boolean screenEv = uses("net/fabricmc/fabric/api/client/screen/v1/");
        if (screenEv) {
            String sT = "(L" + SCREEN + ";II)V";
            hookMethod(SCREEN, "init", "(II)V", true, false, "screenBeforeInit", sT, true);
            hookMethod(SCREEN, "init", "(II)V", false, true, "screenAfterInit", sT, true);
            hookMethod(SCREEN, "removed", "()V", true, false, "screenRemoved", "(L" + SCREEN + ";)V", false);
        }
        if (uses("net/fabricmc/fabric/api/client/screen/v1/ScreenMouseEvents")) {
            String mh = "net/minecraft/client/MouseHandler";
            redirect(mh, SCREEN, "mouseClicked", "(Lnet/minecraft/client/input/MouseButtonEvent;Z)Z", "mouseClicked");
            redirect(mh, SCREEN, "mouseReleased", "(Lnet/minecraft/client/input/MouseButtonEvent;)Z", "mouseReleased");
            redirect(mh, SCREEN, "mouseDragged", "(Lnet/minecraft/client/input/MouseButtonEvent;DD)Z", "mouseDragged");
            redirect(mh, SCREEN, "mouseScrolled", "(DDDD)Z", "mouseScrolled");
        }
    }

    static boolean jdk(String n) {
        return n.startsWith("java/") || n.startsWith("javax/") || n.startsWith("jdk/") || n.startsWith("sun/");
    }

    static TreeSet<String> refs(ClassNode cn) {
        TreeSet<String> r = new TreeSet<>();
        if (cn.superName != null) {
            r.add(cn.superName);
        }
        r.addAll(cn.interfaces);
        for (FieldNode f : cn.fields) {
            typeRef(r, Type.getType(f.desc));
        }
        for (MethodNode m : cn.methods) {
            typeRef(r, Type.getMethodType(m.desc));
            for (AbstractInsnNode n = m.instructions.getFirst(); n != null; n = n.getNext()) {
                if (n instanceof MethodInsnNode) {
                    MethodInsnNode x = (MethodInsnNode) n;
                    r.add(arrBase(x.owner));
                    typeRef(r, Type.getMethodType(x.desc));
                } else if (n instanceof FieldInsnNode) {
                    FieldInsnNode x = (FieldInsnNode) n;
                    r.add(arrBase(x.owner));
                    typeRef(r, Type.getType(x.desc));
                } else if (n instanceof TypeInsnNode) {
                    r.add(arrBase(((TypeInsnNode) n).desc));
                } else if (n instanceof LdcInsnNode && ((LdcInsnNode) n).cst instanceof Type) {
                    typeRef(r, (Type) ((LdcInsnNode) n).cst);
                }
            }
        }
        r.remove(cn.name);
        return r;
    }

    private static String arrBase(String o) {
        return o.startsWith("[") ? (Type.getType(o).getElementType().getSort() == Type.OBJECT
            ? Type.getType(o).getElementType().getInternalName() : "java/lang/Object") : o;
    }

    private static void typeRef(TreeSet<String> r, Type t) {
        if (t.getSort() == Type.METHOD) {
            typeRef(r, t.getReturnType());
            for (Type a : t.getArgumentTypes()) {
                typeRef(r, a);
            }
        } else if (t.getSort() == Type.ARRAY) {
            typeRef(r, t.getElementType());
        } else if (t.getSort() == Type.OBJECT) {
            r.add(t.getInternalName());
        }
    }

    // ------------------------------------------------------------------ weaving

    /** Order that decides execution order of injectors on one site: priority, then mod order, then declaration order. */
    static final Comparator<Injection> ORDER = Comparator
        .<Injection>comparingInt(i -> i.priority)
        .thenComparingInt(i -> i.modIndex)
        .thenComparingInt(i -> i.configIndex)
        .thenComparingInt(i -> i.declIndex);

    void weave() throws IOException {
        List<Injection> live = new ArrayList<>();
        for (Injection i : reader.injections) {
            if (i.hits > 0) {
                live.add(i);
            }
        }
        live.sort(ORDER);
        int n = 0;
        for (Injection i : live) {
            i.site = n++;
        }
        sites = n;
        for (Injection i : live) {
            siteLabels.add(i.mod.id + " " + i.kindName() + " " + i.targetClass.substring(i.targetClass.lastIndexOf('/') + 1)
                + "#" + (i.resolvedMethod == null ? i.selector : i.resolvedMethod) + " <- " + i.label());
        }
        // handlers: static-ize inside copies of the mixin classes, once per mixin class
        Map<String, ClassNode> shipped = new TreeMap<>();
        for (Injection i : live) {
            if (i.kind == Injection.Kind.ACCESSOR_GET || i.kind == Injection.Kind.ACCESSOR_SET
                || i.kind == Injection.Kind.INVOKER) {
                continue;
            }
            ClassNode mc = shipped.get(i.mixinClass);
            if (mc == null) {
                mc = new ClassNode();
                new ClassReader(modBytes(i)).accept(mc, ClassReader.EXPAND_FRAMES);
                mc.visibleAnnotations = null;
                mc.invisibleAnnotations = null;
                mc.access = (mc.access & ~(ACC_PRIVATE | ACC_PROTECTED)) | ACC_PUBLIC;
                shipped.put(i.mixinClass, mc);
            }
            staticize(i, mc);
        }
        Map<String, List<Injection>> perTarget = new TreeMap<>();
        for (Injection i : live) {
            perTarget.computeIfAbsent(i.targetClass, k -> new ArrayList<>()).add(i);
        }
        for (Map.Entry<String, List<Injection>> e : perTarget.entrySet()) {
            ClassNode cn = target(e.getKey());
            Map<String, List<Injection>> byMethod = new TreeMap<>();
            for (Injection i : e.getValue()) {
                if (i.kind == Injection.Kind.ACCESSOR_GET || i.kind == Injection.Kind.ACCESSOR_SET) {
                    addAccessor(cn, i);
                } else if (i.kind == Injection.Kind.INVOKER) {
                    addInvoker(cn, i);
                } else {
                    byMethod.computeIfAbsent(i.resolvedMethod, k -> new ArrayList<>()).add(i);
                }
            }
            for (Map.Entry<String, List<Injection>> m : byMethod.entrySet()) {
                MethodNode mn = null;
                for (MethodNode x : cn.methods) {
                    if ((x.name + x.desc).equals(m.getKey())) {
                        mn = x;
                    }
                }
                weaveMethod(cn, mn, m.getValue());
            }
        }
        applyPlatformHooks();
        // entry bridge at the anchor, after the injectors so every constructor return runs boot once
        ClassNode anchor = target(profile.anchorOwner);
        MethodNode am = null;
        if (anchor != null) {
            for (MethodNode x : anchor.methods) {
                if (x.name.equals(profile.anchorName) && x.desc.equals(profile.anchorDesc)) {
                    am = x;
                }
            }
        }
        if (am == null) {
            err("anchor-missing", null, "entry anchor " + profile.anchor() + " does not exist in the input");
        } else {
            int hits = 0;
            for (AbstractInsnNode x = am.instructions.getFirst(); x != null; x = x.getNext()) {
                if (x.getOpcode() == RETURN) {
                    am.instructions.insertBefore(x, new MethodInsnNode(INVOKESTATIC, BOOT, "run", "()V", false));
                    hits++;
                }
            }
            info("entry-anchor", null, "entry bridge called at " + hits + " return(s) of " + profile.anchor());
        }
        for (ClassNode cn : targets.values()) {
            out.put(cn.name, write(cn));
        }
        for (ClassNode mc : shipped.values()) {
            out.put(mc.name, write(mc));
        }
        for (String ai : reader.accessorInterfaces) {
            out.put(ai, write(stripped(ai)));
        }
        out.putAll(api);
        for (ModJar m : mods.ordered) {
            for (Map.Entry<String, byte[]> e : m.classes().entrySet()) {
                if (!out.containsKey(e.getKey()) && !reader.mixinNodes.containsKey(e.getKey())
                    && !ignoredClasses.contains(e.getKey())
                    && !reader.accessorInterfaces.contains(e.getKey())) {
                    out.put(e.getKey(), e.getValue());
                }
            }
        }
        for (String s : SHIMS) {
            out.put(s, shimBytes(s));
        }
        out.put(JS, annotatedJs(shimBytes(JS)));
        out.put(BOOT, bootClass());
    }

    /** Publish the status JSON to the page: TeaVM turns the annotated native method into this script. */
    private byte[] annotatedJs(byte[] shim) {
        ClassNode cn = new ClassNode();
        new ClassReader(shim).accept(cn, 0);
        for (MethodNode m : cn.methods) {
            if (m.name.equals("publish")) {
                org.objectweb.asm.tree.AnnotationNode a = new org.objectweb.asm.tree.AnnotationNode("Lorg/teavm/jso/JSBody;");
                a.values = new ArrayList<>(java.util.List.of("params", new ArrayList<Object>(java.util.List.of("json")),
                    "script", "try { globalThis.__gaiusFabric = JSON.parse(json); } catch (e) { }"));
                m.visibleAnnotations = new ArrayList<>(java.util.List.of(a));
            }
        }
        return write(cn);
    }

    private byte[] modBytes(Injection i) {
        byte[] b = i.mod.entries.get(i.mixinClass + ".class");
        if (b == null) {
            throw new IllegalStateException("mixin class missing: " + i.mixinClass);
        }
        return b;
    }

    private ClassNode stripped(String name) throws IOException {
        for (ModJar m : mods.ordered) {
            byte[] b = m.entries.get(name + ".class");
            if (b != null) {
                ClassNode cn = new ClassNode();
                new ClassReader(b).accept(cn, 0);
                cn.visibleAnnotations = null;
                cn.invisibleAnnotations = null;
                for (MethodNode mn : cn.methods) {
                    mn.visibleAnnotations = null;
                    mn.invisibleAnnotations = null;
                }
                return cn;
            }
        }
        throw new IOException("accessor interface missing: " + name);
    }

    /** Turn the instance handler into a static method whose first parameter is the target object. */
    private void staticize(Injection i, ClassNode mc) {
        MethodNode h = null;
        for (MethodNode m : mc.methods) {
            if (m.name.equals(i.handlerName) && m.desc.equals(i.handlerDesc)) {
                h = m;
            }
        }
        if (h == null) {
            err("handler-missing", i.mod, i.label() + " not found while shipping the mixin class");
            return;
        }
        if (h.visibleAnnotations != null) {
            h.visibleAnnotations = null;
        }
        h.invisibleAnnotations = null;
        for (AbstractInsnNode n = h.instructions.getFirst(); n != null; n = n.getNext()) {
            if (n instanceof MethodInsnNode) {
                MethodInsnNode x = (MethodInsnNode) n;
                if (x.owner.equals(mc.name) && x.getOpcode() != INVOKESTATIC) {
                    err("unsupported-handler", i.mod, i.label() + " calls instance method " + x.name + " of its own "
                        + "mixin class; merged mixin members are not supported in milestone 1");
                }
            } else if (n instanceof FieldInsnNode) {
                FieldInsnNode x = (FieldInsnNode) n;
                if (x.owner.equals(mc.name) && x.getOpcode() != GETSTATIC && x.getOpcode() != PUTSTATIC) {
                    err("unsupported-handler", i.mod, i.label() + " uses instance field " + x.name
                        + " of its own mixin class (@Shadow/@Unique fields are not supported in milestone 1)");
                }
            }
        }
        h.access = (h.access & ~(ACC_PRIVATE | ACC_PROTECTED)) | ACC_PUBLIC;
        if ((h.access & ACC_STATIC) == 0) {
            h.access |= ACC_STATIC;
            h.desc = "(L" + i.targetClass + ";" + i.handlerDesc.substring(1);
            // local 0 keeps its slot: it simply becomes the first parameter
        }
        i.handlerDesc = h.desc;
        i.handlerStatic = true;
        h.localVariables = null;
        h.visibleLocalVariableAnnotations = null;
        h.invisibleLocalVariableAnnotations = null;
    }

    private void addAccessor(ClassNode cn, Injection i) {
        if (!cn.interfaces.contains(i.mixinClass)) {
            cn.interfaces.add(i.mixinClass);
        }
        FieldNode f = null;
        for (FieldNode x : cn.fields) {
            if (x.name.equals(i.field)) {
                f = x;
            }
        }
        boolean st = (f.access & ACC_STATIC) != 0;
        if (i.mutable) {
            f.access &= ~ACC_FINAL;
        }
        MethodNode m = new MethodNode(ACC_PUBLIC, i.handlerName, i.handlerDesc, null, null);
        InsnList l = m.instructions;
        Type ft = Type.getType(f.desc);
        l.add(hit(i.site));
        if (i.kind == Injection.Kind.ACCESSOR_GET) {
            if (!st) {
                l.add(new VarInsnNode(ALOAD, 0));
            }
            l.add(new FieldInsnNode(st ? GETSTATIC : GETFIELD, cn.name, f.name, f.desc));
            l.add(new InsnNode(ft.getOpcode(IRETURN)));
            m.maxStack = 2;
            m.maxLocals = 1;
        } else {
            if (!st) {
                l.add(new VarInsnNode(ALOAD, 0));
            }
            l.add(new VarInsnNode(ft.getOpcode(ILOAD), 1));
            l.add(new FieldInsnNode(st ? PUTSTATIC : PUTFIELD, cn.name, f.name, f.desc));
            l.add(new InsnNode(RETURN));
            m.maxStack = 3;
            m.maxLocals = 1 + ft.getSize();
        }
        cn.methods.add(m);
    }

    private void addInvoker(ClassNode cn, Injection i) {
        if (!cn.interfaces.contains(i.mixinClass)) {
            cn.interfaces.add(i.mixinClass);
        }
        int at = i.resolvedMethod.indexOf('(');
        String name = i.resolvedMethod.substring(0, at);
        String desc = i.resolvedMethod.substring(at);
        boolean st = false;
        for (MethodNode x : cn.methods) {
            if (x.name.equals(name) && x.desc.equals(desc)) {
                st = (x.access & ACC_STATIC) != 0;
            }
        }
        MethodNode m = new MethodNode(ACC_PUBLIC, i.handlerName, i.handlerDesc, null, null);
        InsnList l = m.instructions;
        l.add(hit(i.site));
        int slot = 1;
        if (!st) {
            l.add(new VarInsnNode(ALOAD, 0));
        }
        for (Type t : Type.getArgumentTypes(i.handlerDesc)) {
            l.add(new VarInsnNode(t.getOpcode(ILOAD), slot));
            slot += t.getSize();
        }
        boolean iface = (cn.access & ACC_INTERFACE) != 0;
        l.add(new MethodInsnNode(st ? INVOKESTATIC : (iface ? INVOKEINTERFACE : INVOKEVIRTUAL), cn.name, name, desc, iface));
        l.add(new InsnNode(Type.getReturnType(desc).getOpcode(IRETURN)));
        m.maxStack = slot + 3;
        m.maxLocals = slot;
        cn.methods.add(m);
    }

    private InsnList hit(int site) {
        InsnList l = new InsnList();
        l.add(intPush(site));
        l.add(new MethodInsnNode(INVOKESTATIC, RT, "hit", "(I)V", false));
        return l;
    }

    private static AbstractInsnNode intPush(int v) {
        if (v >= -1 && v <= 5) {
            return new InsnNode(ICONST_0 + v);
        }
        if (v >= Byte.MIN_VALUE && v <= Byte.MAX_VALUE) {
            return new IntInsnNode(BIPUSH, v);
        }
        if (v >= Short.MIN_VALUE && v <= Short.MAX_VALUE) {
            return new IntInsnNode(SIPUSH, v);
        }
        return new LdcInsnNode(v);
    }

    private void loadArgs(InsnList l, MethodNode tm, boolean skipFirst) {
        Type[] a = Type.getArgumentTypes(tm.desc);
        int slot = (tm.access & ACC_STATIC) != 0 ? 0 : 1;
        for (Type t : a) {
            l.add(new VarInsnNode(t.getOpcode(ILOAD), slot));
            slot += t.getSize();
        }
    }

    private void weaveMethod(ClassNode cn, MethodNode tm, List<Injection> list) {
        list.sort(ORDER);
        boolean isStatic = (tm.access & ACC_STATIC) != 0;
        List<Injection> heads = new ArrayList<>();
        List<Injection> rets = new ArrayList<>();
        for (Injection i : list) {
            (i.kind == Injection.Kind.INJECT_HEAD ? heads : rets).add(i);
        }
        Type rt = Type.getReturnType(tm.desc);
        int tmp = Math.max(tm.maxLocals, argSlots(tm));
        InsnList head = new InsnList();
        for (Injection i : heads) {
            int ci = tmp;
            head.add(newCi(tm, rt, i.cancellable, i.mixinClass + "." + i.handlerName + "@HEAD", null));
            head.add(new VarInsnNode(ASTORE, ci));
            head.add(hit(i.site));
            if (!isStatic) {
                head.add(new VarInsnNode(ALOAD, 0));
            }
            loadArgs(head, tm, false);
            head.add(new VarInsnNode(ALOAD, ci));
            head.add(new MethodInsnNode(INVOKESTATIC, i.mixinClass, i.handlerName, i.handlerDesc, false));
            if (i.cancellable) {
                LabelNode go = new LabelNode();
                head.add(new VarInsnNode(ALOAD, ci));
                head.add(new MethodInsnNode(INVOKEVIRTUAL, CI, "isCancelled", "()Z", false));
                head.add(new JumpInsnNode(IFEQ, go));
                if (rt.getSort() == Type.VOID) {
                    head.add(new InsnNode(RETURN));
                } else {
                    head.add(new VarInsnNode(ALOAD, ci));
                    head.add(new MethodInsnNode(INVOKEVIRTUAL, CIR, "gaius$value", "()Ljava/lang/Object;", false));
                    head.add(unbox(rt));
                    head.add(new InsnNode(rt.getOpcode(IRETURN)));
                }
                head.add(go);
            }
        }
        if (head.size() > 0) {
            tm.instructions.insert(head);
        }
        if (!rets.isEmpty()) {
            for (AbstractInsnNode n = tm.instructions.getFirst(); n != null; ) {
                AbstractInsnNode next = n.getNext();
                if (n.getOpcode() >= IRETURN && n.getOpcode() <= RETURN) {
                    tm.instructions.insertBefore(n, returnBlock(tm, rt, rets, tmp));
                }
                n = next;
            }
        }
        tm.maxLocals = tmp + 4 + rt.getSize();
        tm.maxStack = Math.max(tm.maxStack, 16);
        tm.localVariables = null;
    }

    private int argSlots(MethodNode tm) {
        int s = (tm.access & ACC_STATIC) != 0 ? 0 : 1;
        for (Type t : Type.getArgumentTypes(tm.desc)) {
            s += t.getSize();
        }
        return s;
    }

    private InsnList newCi(MethodNode tm, Type rt, boolean cancellable, String id, Integer valueLocal) {
        InsnList l = new InsnList();
        String cls = rt.getSort() == Type.VOID ? CI : CIR;
        l.add(new TypeInsnNode(NEW, cls));
        l.add(new InsnNode(DUP));
        l.add(new LdcInsnNode(id));
        l.add(new InsnNode(cancellable ? ICONST_1 : ICONST_0));
        if (valueLocal != null) {
            l.add(new VarInsnNode(rt.getOpcode(ILOAD), valueLocal));
            l.add(box(rt));
            l.add(new MethodInsnNode(INVOKESPECIAL, cls, "<init>", "(Ljava/lang/String;ZLjava/lang/Object;)V", false));
        } else {
            l.add(new MethodInsnNode(INVOKESPECIAL, cls, "<init>", "(Ljava/lang/String;Z)V", false));
        }
        return l;
    }

    /** Code placed before one return instruction; for value returns the value is on the stack on entry and exit. */
    private InsnList returnBlock(MethodNode tm, Type rt, List<Injection> rets, int tmp) {
        InsnList l = new InsnList();
        boolean isStatic = (tm.access & ACC_STATIC) != 0;
        boolean isVoid = rt.getSort() == Type.VOID;
        int val = tmp + 1;          // current return value
        int ci = tmp;               // callback object
        if (!isVoid) {
            l.add(new VarInsnNode(rt.getOpcode(ISTORE), val));
        }
        for (Injection i : rets) {
            if (i.kind == Injection.Kind.MODIFY_RETURN) {
                l.add(hit(i.site));
                if (!isStatic) {
                    l.add(new VarInsnNode(ALOAD, 0));
                }
                l.add(new VarInsnNode(rt.getOpcode(ILOAD), val));
                loadArgs(l, tm, false);
                l.add(new MethodInsnNode(INVOKESTATIC, i.mixinClass, i.handlerName, i.handlerDesc, false));
                l.add(new VarInsnNode(rt.getOpcode(ISTORE), val));
            } else {
                l.add(newCi(tm, rt, i.cancellable, i.mixinClass + "." + i.handlerName + "@RETURN", isVoid ? null : Integer.valueOf(val)));
                l.add(new VarInsnNode(ASTORE, ci));
                l.add(hit(i.site));
                if (!isStatic) {
                    l.add(new VarInsnNode(ALOAD, 0));
                }
                loadArgs(l, tm, false);
                l.add(new VarInsnNode(ALOAD, ci));
                l.add(new MethodInsnNode(INVOKESTATIC, i.mixinClass, i.handlerName, i.handlerDesc, false));
                if (!isVoid) {
                    l.add(new VarInsnNode(ALOAD, ci));
                    l.add(new MethodInsnNode(INVOKEVIRTUAL, CIR, "gaius$value", "()Ljava/lang/Object;", false));
                    l.add(unbox(rt));
                    l.add(new VarInsnNode(rt.getOpcode(ISTORE), val));
                }
            }
        }
        if (!isVoid) {
            l.add(new VarInsnNode(rt.getOpcode(ILOAD), val));
        }
        return l;
    }

    private static AbstractInsnNode box(Type t) {
        switch (t.getSort()) {
            case Type.BOOLEAN: return new MethodInsnNode(INVOKESTATIC, "java/lang/Boolean", "valueOf", "(Z)Ljava/lang/Boolean;", false);
            case Type.CHAR: return new MethodInsnNode(INVOKESTATIC, "java/lang/Character", "valueOf", "(C)Ljava/lang/Character;", false);
            case Type.BYTE: return new MethodInsnNode(INVOKESTATIC, "java/lang/Byte", "valueOf", "(B)Ljava/lang/Byte;", false);
            case Type.SHORT: return new MethodInsnNode(INVOKESTATIC, "java/lang/Short", "valueOf", "(S)Ljava/lang/Short;", false);
            case Type.INT: return new MethodInsnNode(INVOKESTATIC, "java/lang/Integer", "valueOf", "(I)Ljava/lang/Integer;", false);
            case Type.LONG: return new MethodInsnNode(INVOKESTATIC, "java/lang/Long", "valueOf", "(J)Ljava/lang/Long;", false);
            case Type.FLOAT: return new MethodInsnNode(INVOKESTATIC, "java/lang/Float", "valueOf", "(F)Ljava/lang/Float;", false);
            case Type.DOUBLE: return new MethodInsnNode(INVOKESTATIC, "java/lang/Double", "valueOf", "(D)Ljava/lang/Double;", false);
            default: return new InsnNode(NOP);
        }
    }

    private static InsnList unbox(Type t) {
        InsnList l = new InsnList();
        String[] c;
        switch (t.getSort()) {
            case Type.BOOLEAN: c = new String[] {"java/lang/Boolean", "booleanValue", "()Z"}; break;
            case Type.CHAR: c = new String[] {"java/lang/Character", "charValue", "()C"}; break;
            case Type.BYTE: c = new String[] {"java/lang/Byte", "byteValue", "()B"}; break;
            case Type.SHORT: c = new String[] {"java/lang/Short", "shortValue", "()S"}; break;
            case Type.INT: c = new String[] {"java/lang/Integer", "intValue", "()I"}; break;
            case Type.LONG: c = new String[] {"java/lang/Long", "longValue", "()J"}; break;
            case Type.FLOAT: c = new String[] {"java/lang/Float", "floatValue", "()F"}; break;
            case Type.DOUBLE: c = new String[] {"java/lang/Double", "doubleValue", "()D"}; break;
            default:
                if (!t.getInternalName().equals("java/lang/Object")) {
                    l.add(new TypeInsnNode(CHECKCAST, t.getSort() == Type.ARRAY ? t.getDescriptor() : t.getInternalName()));
                }
                return l;
        }
        l.add(new TypeInsnNode(CHECKCAST, c[0]));
        l.add(new MethodInsnNode(INVOKEVIRTUAL, c[0], c[1], c[2], false));
        return l;
    }

    // ------------------------------------------------------------------ boot class

    /** dev/gaius/fabric/rt/Boot.run(): initialize counters once, then run entrypoints in lock order, isolated per mod. */
    private byte[] bootClass() {
        ClassNode cn = new ClassNode();
        cn.version = V17;
        cn.access = ACC_PUBLIC | ACC_FINAL | ACC_SUPER;
        cn.name = BOOT;
        cn.superName = "java/lang/Object";
        cn.fields.add(new FieldNode(ACC_PRIVATE | ACC_STATIC, "done", "Z", null, null));
        MethodNode m = new MethodNode(ACC_PUBLIC | ACC_STATIC, "run", "()V", null, null);
        InsnList l = m.instructions;
        LabelNode go = new LabelNode();
        l.add(new FieldInsnNode(GETSTATIC, BOOT, "done", "Z"));
        l.add(new JumpInsnNode(IFEQ, go));
        l.add(new InsnNode(RETURN));
        l.add(go);
        l.add(new InsnNode(ICONST_1));
        l.add(new FieldInsnNode(PUTSTATIC, BOOT, "done", "Z"));
        l.add(intPush(sites));
        l.add(new InsnNode(safeMode ? ICONST_1 : ICONST_0));
        l.add(intPush(siteLabels.size()));
        l.add(new TypeInsnNode(ANEWARRAY, "java/lang/String"));
        for (int k = 0; k < siteLabels.size(); k++) {
            l.add(new InsnNode(DUP));
            l.add(intPush(k));
            l.add(new LdcInsnNode(siteLabels.get(k)));
            l.add(new InsnNode(AASTORE));
        }
        l.add(new MethodInsnNode(INVOKESTATIC, RT, "init", "(IZ[Ljava/lang/String;)V", false));
        l.add(intPush(mods.ordered.size()));
        l.add(new TypeInsnNode(ANEWARRAY, "java/lang/String"));
        for (int k = 0; k < mods.ordered.size(); k++) {
            l.add(new InsnNode(DUP));
            l.add(intPush(k));
            l.add(new LdcInsnNode(mods.ordered.get(k).id));
            l.add(new InsnNode(AASTORE));
        }
        l.add(new MethodInsnNode(INVOKESTATIC, RT, "mods", "([Ljava/lang/String;)V", false));
        String[][] phases = {{"main", "net/fabricmc/api/ModInitializer", "onInitialize"},
            {"client", "net/fabricmc/api/ClientModInitializer", "onInitializeClient"}};
        for (String[] ph : phases) {
            for (ModJar mod : mods.ordered) {
                List<String> eps = mod.entrypoints.get(ph[0]);
                if (eps == null) {
                    continue;
                }
                for (String ep : eps) {
                    String cls = ep.replace('.', '/');
                    LabelNode start = new LabelNode();
                    LabelNode end = new LabelNode();
                    LabelNode handler = new LabelNode();
                    LabelNode after = new LabelNode();
                    l.add(new LdcInsnNode(mod.id));
                    l.add(new MethodInsnNode(INVOKESTATIC, RT, "enabled", "(Ljava/lang/String;)Z", false));
                    l.add(new JumpInsnNode(IFEQ, after));
                    l.add(start);
                    l.add(new TypeInsnNode(NEW, cls));
                    l.add(new InsnNode(DUP));
                    l.add(new MethodInsnNode(INVOKESPECIAL, cls, "<init>", "()V", false));
                    l.add(new MethodInsnNode(INVOKEINTERFACE, ph[1], ph[2], "()V", true));
                    l.add(end);
                    l.add(new LdcInsnNode(mod.id));
                    l.add(new LdcInsnNode(ph[0] + ":" + cls));
                    l.add(new MethodInsnNode(INVOKESTATIC, RT, "entered", "(Ljava/lang/String;Ljava/lang/String;)V", false));
                    l.add(new JumpInsnNode(GOTO, after));
                    l.add(handler);
                    l.add(new VarInsnNode(ASTORE, 0));
                    l.add(new LdcInsnNode(mod.id));
                    l.add(new LdcInsnNode(ph[0] + ":" + cls));
                    l.add(new VarInsnNode(ALOAD, 0));
                    l.add(new MethodInsnNode(INVOKESTATIC, RT, "failed",
                        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/Throwable;)V", false));
                    l.add(after);
                    m.tryCatchBlocks.add(new org.objectweb.asm.tree.TryCatchBlockNode(start, end, handler, "java/lang/Throwable"));
                }
            }
        }
        l.add(new InsnNode(RETURN));
        m.maxStack = 8;
        m.maxLocals = 1;
        cn.methods.add(m);
        return write(cn);
    }

    // ------------------------------------------------------------------ output

    private byte[] write(ClassNode cn) {
        hier.addAll(game);
        ClassWriter cw = new ClassWriter(ClassWriter.COMPUTE_FRAMES) {
            @Override
            protected String getCommonSuperClass(String a, String b) {
                return hier.commonSuper(a, b);
            }
        };
        cn.accept(cw);
        return cw.toByteArray();
    }

    Map<String, Object> receipt() {
        List<Object> inj = new ArrayList<>();
        for (Injection i : reader.injections) {
            inj.add(i.json());
        }
        return Json.map("injections", inj, "sites", (long) sites);
    }
}
