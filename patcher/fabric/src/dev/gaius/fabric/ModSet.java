package dev.gaius.fabric;

import java.io.IOException;
import java.nio.file.DirectoryStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.TreeSet;

/** The set of mods taking part in one build: discovery, dependency resolution, stable order, lock file. */
final class ModSet {
    static final String LOADER_SHIM_VERSION = "0.19.6";
    static final String FABRIC_API_VERSION = "0.140.0+gaius";

    final Profile profile;
    /** True when the Fabric API subset of this tool is available (--api-src given). */
    boolean fabricApi;
    final List<Finding> findings = new ArrayList<>();
    /** Top-level and nested mod archives, flattened and deduplicated, in resolved execution order. */
    final List<ModJar> ordered = new ArrayList<>();
    final List<ModJar> skipped = new ArrayList<>();
    final Map<String, ModJar> byId = new TreeMap<>();
    final List<ModJar> topLevel = new ArrayList<>();

    ModSet(Profile profile) {
        this.profile = profile;
    }

    static List<Path> discover(Path dirOrJar) throws IOException {
        List<Path> r = new ArrayList<>();
        if (Files.isDirectory(dirOrJar)) {
            try (DirectoryStream<Path> ds = Files.newDirectoryStream(dirOrJar, "*.jar")) {
                for (Path p : ds) {
                    r.add(p);
                }
            }
            Collections.sort(r);
        } else {
            r.add(dirOrJar);
        }
        return r;
    }

    void load(List<Path> jars) throws IOException {
        List<ModJar> all = new ArrayList<>();
        for (Path p : jars) {
            ModJar m;
            try {
                m = ModJar.load(p);
            } catch (IOException e) {
                findings.add(new Finding(Finding.Sev.ERROR, "unreadable-mod", null, e.getMessage()));
                continue;
            }
            topLevel.add(m);
            all.add(m);
            flatten(m, all);
        }
        // deduplicate by id: top-level wins; among nested, highest version, then first seen
        Map<String, ModJar> chosen = new LinkedHashMap<>();
        for (ModJar m : all) {
            ModJar prev = chosen.get(m.id);
            if (prev == null) {
                chosen.put(m.id, m);
            } else if (prev.sha256.equals(m.sha256)) {
                continue;
            } else if (!prev.isNested && !m.isNested) {
                findings.add(new Finding(Finding.Sev.ERROR, "duplicate-mod", m.id,
                    "mod id supplied by two different jars: " + prev.path + " and " + m.path));
            } else if (prev.isNested && m.isNested && Version.compare(m.version, prev.version) > 0) {
                chosen.put(m.id, m);
            } else if (prev.isNested && !m.isNested) {
                chosen.put(m.id, m);
            }
        }
        for (ModJar m : chosen.values()) {
            if (m.environment.equals("server")) {
                skipped.add(m);
                findings.add(new Finding(Finding.Sev.INFO, "server-only-skipped", m.id,
                    "environment=server, not part of a client build"));
            } else {
                byId.put(m.id, m);
            }
        }
        resolve();
    }

    private void flatten(ModJar m, List<ModJar> out) {
        for (ModJar n : m.nested) {
            out.add(n);
            flatten(n, out);
        }
    }

    private Map<String, String> provided() {
        Map<String, String> p = new TreeMap<>();
        p.put("minecraft", profile.minecraftVersion);
        p.put("java", String.valueOf(Runtime.version().feature()));
        p.put("fabricloader", LOADER_SHIM_VERSION);
        if (fabricApi) {
            p.put("fabric-api", FABRIC_API_VERSION);
            p.put("fabric-api-base", FABRIC_API_VERSION);
            p.put("fabric-lifecycle-events-v1", FABRIC_API_VERSION);
            p.put("fabric-screen-api-v1", FABRIC_API_VERSION);
        }
        for (ModJar m : byId.values()) {
            p.put(m.id, m.version);
            for (String alias : m.provides) {
                p.put(alias, m.version);
            }
        }
        return p;
    }

    private void resolve() {
        Map<String, String> prov = provided();
        for (ModJar m : byId.values()) {
            for (Map.Entry<String, Object> d : m.depends.entrySet()) {
                String have = prov.get(d.getKey());
                if (have == null) {
                    String why = d.getKey().startsWith("fabric") && !d.getKey().equals("fabricloader")
                        ? " (this Fabric API module is not provided by Gaius; provided: client tick and screen mouse events)" : "";
                    findings.add(new Finding(Finding.Sev.ERROR, "missing-dependency", m.id,
                        "requires " + d.getKey() + " " + d.getValue() + ", not present" + why));
                    continue;
                }
                try {
                    if (!Version.matches(d.getValue(), have)) {
                        findings.add(new Finding(Finding.Sev.ERROR, "dependency-version", m.id,
                            "requires " + d.getKey() + " " + d.getValue() + ", have " + have));
                    }
                } catch (IllegalArgumentException e) {
                    findings.add(new Finding(Finding.Sev.ERROR, "dependency-predicate", m.id,
                        "cannot evaluate " + d.getKey() + " " + d.getValue() + ": " + e.getMessage()));
                }
            }
            for (Map.Entry<String, Object> b : m.breaks.entrySet()) {
                String have = prov.get(b.getKey());
                if (have == null) {
                    continue;
                }
                try {
                    if (Version.matches(b.getValue(), have)) {
                        findings.add(new Finding(Finding.Sev.ERROR, "breaks", m.id,
                            "declares it breaks " + b.getKey() + " " + b.getValue() + "; present is " + have));
                    }
                } catch (IllegalArgumentException e) {
                    findings.add(new Finding(Finding.Sev.WARN, "breaks-predicate", m.id, e.getMessage()));
                }
            }
        }
        // stable topological order: dependencies first, ties by id
        TreeSet<String> done = new TreeSet<>();
        TreeSet<String> visiting = new TreeSet<>();
        for (String id : byId.keySet()) {
            visit(id, done, visiting);
        }
    }

    private void visit(String id, TreeSet<String> done, TreeSet<String> visiting) {
        if (done.contains(id)) {
            return;
        }
        ModJar m = byId.get(id);
        if (m == null) {
            return;
        }
        if (!visiting.add(id)) {
            findings.add(new Finding(Finding.Sev.ERROR, "dependency-cycle", id, "dependency cycle through " + id));
            return;
        }
        TreeSet<String> deps = new TreeSet<>(m.depends.keySet());
        for (String d : deps) {
            if (byId.containsKey(d)) {
                visit(d, done, visiting);
            } else {
                for (ModJar o : byId.values()) {
                    if (o.provides.contains(d)) {
                        visit(o.id, done, visiting);
                    }
                }
            }
        }
        visiting.remove(id);
        done.add(id);
        ordered.add(m);
    }

    String modsetHash() {
        StringBuilder b = new StringBuilder();
        for (ModJar m : ordered) {
            b.append(m.id).append('@').append(m.version).append('=').append(m.sha256).append('\n');
        }
        return Hash.sha256(b.toString().getBytes(java.nio.charset.StandardCharsets.UTF_8));
    }

    /** The lock: SHA-256 of the original jars, nested dependencies, the mapping/input identity and the execution order. */
    Map<String, Object> lock(String inputJarSha256, Map<String, Object> mixinPlan) {
        List<Object> mods = new ArrayList<>();
        for (ModJar m : ordered) {
            List<Object> nested = new ArrayList<>();
            for (ModJar n : m.nested) {
                nested.add(Json.map("id", n.id, "version", n.version, "path", n.path, "sha256", n.sha256,
                    "bytes", n.size));
            }
            List<Object> cfgs = new ArrayList<>();
            for (String[] c : m.mixinConfigs) {
                byte[] cb = m.entries.get(c[0]);
                cfgs.add(Json.map("path", c[0], "environment", c[1],
                    "sha256", cb == null ? "MISSING" : Hash.sha256(cb)));
            }
            Map<String, Object> eps = new TreeMap<>();
            for (Map.Entry<String, List<String>> e : m.entrypoints.entrySet()) {
                eps.put(e.getKey(), new ArrayList<Object>(e.getValue()));
            }
            mods.add(Json.map("id", m.id, "version", m.version, "file", m.path, "sha256", m.sha256, "bytes", m.size,
                "environment", m.environment, "nested", nested, "mixinConfigs", cfgs, "entrypoints", eps));
        }
        List<Object> order = new ArrayList<>();
        for (ModJar m : ordered) {
            order.add(m.id);
        }
        Map<String, Object> l = Json.map("schema", 1L, "kind", "gaius-fabric-mods-lock",
            "profile", profile.name, "minecraft", profile.minecraftVersion, "anchor", profile.anchor(),
            "tool", Json.map("name", "gaius-fabric", "version", Cli.VERSION, "asm", "9.8"),
            "inputs", Json.map("clientJarSha256", inputJarSha256, "namespace", "mojang-official"),
            "mods", mods, "order", order, "modsetHash", modsetHash());
        if (mixinPlan != null) {
            l.put("mixinOrder", mixinPlan);
        }
        return l;
    }
}
