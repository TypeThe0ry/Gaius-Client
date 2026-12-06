package dev.gaius.fabric;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/** A Fabric mod archive read statically: declarations and class bytes only, nothing is executed. */
final class ModJar {
    static final long MAX_TOTAL = 512L << 20;
    static final int MAX_ENTRIES = 50_000;

    String path;           // display path (file name, or outer!inner for nested)
    String sha256;
    long size;
    byte[] raw;
    final Map<String, byte[]> entries = new TreeMap<>();
    Map<String, Object> meta;
    String id;
    String version;
    String name;
    String environment = "*";
    final List<ModJar> nested = new ArrayList<>();
    boolean isNested;

    // declared relations
    final Map<String, Object> depends = new LinkedHashMap<>();
    final Map<String, Object> breaks = new LinkedHashMap<>();
    final List<String> provides = new ArrayList<>();
    /** entrypoint kind (main/client/server/other) to class names; method refs and adapters are recorded as unsupported. */
    final Map<String, List<String>> entrypoints = new LinkedHashMap<>();
    final List<String> unsupportedEntrypoints = new ArrayList<>();
    /** mixin config path and environment. */
    final List<String[]> mixinConfigs = new ArrayList<>();
    String accessWidener;

    static ModJar load(Path file) throws IOException {
        byte[] b = Files.readAllBytes(file);
        ModJar m = fromBytes(file.getFileName().toString(), b, false, new long[] {0}, 0);
        return m;
    }

    static ModJar fromBytes(String path, byte[] b, boolean nestedJar, long[] budget, int depth) throws IOException {
        ModJar m = new ModJar();
        m.path = path;
        m.raw = b;
        m.size = b.length;
        m.sha256 = Hash.sha256(b);
        m.isNested = nestedJar;
        try (ZipInputStream z = new ZipInputStream(new ByteArrayInputStream(b), StandardCharsets.UTF_8)) {
            ZipEntry e;
            int n = 0;
            while ((e = z.getNextEntry()) != null) {
                if (++n > MAX_ENTRIES) {
                    throw new IOException(path + ": too many entries");
                }
                String name = e.getName();
                if (e.isDirectory()) {
                    continue;
                }
                if (name.startsWith("/") || name.contains("..") || name.contains("\\")) {
                    throw new IOException(path + ": unsafe entry name " + name);
                }
                byte[] data = readLimited(z, budget);
                if (m.entries.put(name, data) != null) {
                    throw new IOException(path + ": duplicate entry " + name);
                }
            }
        }
        byte[] fmj = m.entries.get("fabric.mod.json");
        if (fmj == null) {
            throw new IOException(path + ": no fabric.mod.json");
        }
        m.parseMeta(new String(fmj, StandardCharsets.UTF_8));
        if (depth < 3) {
            List<Object> jars = Json.arr(m.meta.get("jars"));
            if (jars != null) {
                for (Object o : jars) {
                    Map<String, Object> jo = Json.obj(o);
                    String f = jo == null ? null : Json.str(jo.get("file"));
                    byte[] nb = f == null ? null : m.entries.get(f);
                    if (nb == null) {
                        throw new IOException(path + ": nested jar listed but missing: " + f);
                    }
                    ModJar nm = fromBytes(path + "!" + f, nb, true, budget, depth + 1);
                    m.nested.add(nm);
                }
            }
        } else if (Json.arr(m.meta.get("jars")) != null && !Json.arr(m.meta.get("jars")).isEmpty()) {
            throw new IOException(path + ": nested jars deeper than 3 levels");
        }
        return m;
    }

    private static byte[] readLimited(InputStream in, long[] budget) throws IOException {
        ByteArrayOutputStream o = new ByteArrayOutputStream();
        byte[] buf = new byte[1 << 15];
        int n;
        while ((n = in.read(buf)) > 0) {
            budget[0] += n;
            if (budget[0] > MAX_TOTAL) {
                throw new IOException("archive expands beyond " + (MAX_TOTAL >> 20) + " MiB");
            }
            o.write(buf, 0, n);
        }
        return o.toByteArray();
    }

    private void parseMeta(String text) throws IOException {
        Object top;
        try {
            top = Json.parse(text);
        } catch (IllegalArgumentException e) {
            throw new IOException(path + ": fabric.mod.json: " + e.getMessage());
        }
        meta = Json.obj(top);
        if (meta == null) {
            throw new IOException(path + ": fabric.mod.json is not an object");
        }
        Object sv = meta.get("schemaVersion");
        if (sv != null && !(sv instanceof Long && ((Long) sv) == 1L)) {
            throw new IOException(path + ": unsupported schemaVersion " + sv);
        }
        id = Json.str(meta.get("id"));
        version = Json.str(meta.get("version"));
        if (id == null || !id.matches("[a-z][a-z0-9-_]{1,63}")) {
            throw new IOException(path + ": invalid mod id " + id);
        }
        if (version == null) {
            throw new IOException(path + ": missing version");
        }
        name = meta.get("name") instanceof String ? (String) meta.get("name") : id;
        if (meta.get("environment") instanceof String) {
            environment = (String) meta.get("environment");
        }
        Map<String, Object> d = Json.obj(meta.get("depends"));
        if (d != null) {
            depends.putAll(d);
        }
        Map<String, Object> br = Json.obj(meta.get("breaks"));
        if (br != null) {
            breaks.putAll(br);
        }
        List<Object> pr = Json.arr(meta.get("provides"));
        if (pr != null) {
            for (Object o : pr) {
                provides.add(String.valueOf(o));
            }
        }
        Map<String, Object> ep = Json.obj(meta.get("entrypoints"));
        if (ep != null) {
            for (Map.Entry<String, Object> e : ep.entrySet()) {
                List<Object> items = Json.arr(e.getValue());
                if (items == null) {
                    unsupportedEntrypoints.add(e.getKey() + ": not an array");
                    continue;
                }
                for (Object it : items) {
                    String cls = null;
                    if (it instanceof String) {
                        cls = (String) it;
                    } else if (Json.obj(it) != null) {
                        Map<String, Object> io = Json.obj(it);
                        String adapter = Json.str(io.get("adapter"));
                        if (adapter != null && !adapter.equals("default")) {
                            unsupportedEntrypoints.add(e.getKey() + ": adapter " + adapter);
                            continue;
                        }
                        cls = Json.str(io.get("value"));
                    }
                    if (cls == null) {
                        unsupportedEntrypoints.add(e.getKey() + ": unreadable entry");
                    } else if (cls.contains("::")) {
                        unsupportedEntrypoints.add(e.getKey() + ": method/field reference " + cls);
                    } else {
                        entrypoints.computeIfAbsent(e.getKey(), k -> new ArrayList<>()).add(cls);
                    }
                }
            }
        }
        List<Object> mx = Json.arr(meta.get("mixins"));
        if (mx != null) {
            for (Object o : mx) {
                if (o instanceof String) {
                    mixinConfigs.add(new String[] {(String) o, "*"});
                } else if (Json.obj(o) != null) {
                    Map<String, Object> mo = Json.obj(o);
                    String env = mo.get("environment") instanceof String ? (String) mo.get("environment") : "*";
                    mixinConfigs.add(new String[] {Json.str(mo.get("config")), env});
                }
            }
        }
        accessWidener = Json.str(meta.get("accessWidener"));
    }

    /** Every class name (internal form) this jar carries, including nested jars when requested. */
    Map<String, byte[]> classes() {
        Map<String, byte[]> r = new TreeMap<>();
        for (Map.Entry<String, byte[]> e : entries.entrySet()) {
            if (e.getKey().endsWith(".class") && !e.getKey().startsWith("META-INF/")) {
                r.put(e.getKey().substring(0, e.getKey().length() - 6), e.getValue());
            }
        }
        return r;
    }
}
