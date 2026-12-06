package dev.gaius.fabric;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.zip.Deflater;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import java.util.zip.ZipOutputStream;

/**
 * gaius-fabric: build-time Fabric support for GaiusPatcher.
 *   preflight  parse mods, resolve every injection against the input jar, report; exit 1 on any error.
 *   weave      preflight, then write the woven client jar, mods.lock.json and receipt.json (deterministic).
 *   restore    verify the untouched input against the lock and copy it back as the boot jar.
 */
public final class Cli {
    static final String VERSION = "1.0.0-m1";

    private Cli() {
    }

    public static void main(String[] a) throws Exception {
        System.exit(run(a));
    }

    static Map<String, String> opts(String[] a, int from) {
        Map<String, String> o = new TreeMap<>();
        for (int i = from; i < a.length; i++) {
            if (!a[i].startsWith("--")) {
                throw new IllegalArgumentException("unexpected argument " + a[i]);
            }
            String k = a[i].substring(2);
            if (k.equals("safe-mode")) {
                o.put(k, "1");
            } else if (i + 1 < a.length) {
                o.put(k, a[++i]);
            } else {
                throw new IllegalArgumentException("missing value for " + a[i]);
            }
        }
        return o;
    }

    static int run(String[] a) throws Exception {
        if (a.length == 0) {
            System.err.println("usage: gaius-fabric preflight|weave|restore --client-jar J --mods DIR|JAR [--profile 26.3] "
                + "[--mc V] [--anchor owner.name(desc)] [--out DIR] [--out-jar J] [--lock-in FILE] [--safe-mode]");
            return 2;
        }
        Map<String, String> o = opts(a, 1);
        if (a[0].equals("mrpack")) {
            return mrpack(o);
        }
        Path jar = Paths.get(need(o, "client-jar"));
        String prof = o.getOrDefault("profile", "26.3");
        Profile profile = Profile.of(prof, o.get("mc"), o.get("anchor"));
        String jarSha = Hash.sha256(jar);
        if (a[0].equals("restore")) {
            return restore(o, jar, jarSha);
        }
        boolean weave = a[0].equals("weave");
        if (!weave && !a[0].equals("preflight")) {
            System.err.println("unknown command " + a[0]);
            return 2;
        }
        Path outDir = Paths.get(o.getOrDefault("out", "fabric-out"));
        Files.createDirectories(outDir);

        ModSet ms = new ModSet(profile);
        ms.fabricApi = o.containsKey("api-src");
        ms.load(ModSet.discover(Paths.get(need(o, "mods"))));
        MixinReader reader = new MixinReader();
        for (int i = 0; i < ms.ordered.size(); i++) {
            reader.read(ms.ordered.get(i), i);
        }
        Map<String, byte[]> game = new TreeMap<>();
        Map<String, byte[]> entries = new TreeMap<>();
        try (ZipFile z = new ZipFile(jar.toFile())) {
            for (java.util.Enumeration<? extends ZipEntry> e = z.entries(); e.hasMoreElements();) {
                ZipEntry ze = e.nextElement();
                if (ze.isDirectory()) {
                    continue;
                }
                byte[] b;
                try (InputStream in = z.getInputStream(ze)) {
                    b = in.readAllBytes();
                }
                entries.put(ze.getName(), b);
                if (ze.getName().endsWith(".class")) {
                    game.put(ze.getName().substring(0, ze.getName().length() - 6), b);
                }
            }
        }
        Weaver w = new Weaver(profile, ms, reader, game);
        if (o.containsKey("classpath")) {
            for (String e : o.get("classpath").split(java.io.File.pathSeparator)) {
                if (!e.isEmpty()) {
                    w.addLibrary(Paths.get(e));
                }
            }
        }
        w.safeMode = o.containsKey("safe-mode");
        w.gameJar = jar;
        if (o.containsKey("api-src")) {
            w.apiSource = Paths.get(o.get("api-src"));
        }
        w.resolve();
        w.checkModCode();

        List<Finding> all = new ArrayList<>(ms.findings);
        all.addAll(reader.findings);
        all.addAll(w.findings);
        boolean ok = !Finding.hasError(all);
        if (ok && weave) {
            w.weave();
            ok = !Finding.hasError(w.findings) && !Finding.hasError(all);
        }
        for (Finding f : all) {
            System.out.println(f.line());
        }
        for (Finding f : w.findings) {
            if (!all.contains(f)) {
                System.out.println(f.line());
                all.add(f);
            }
        }
        ok = !Finding.hasError(all);

        Map<String, Object> lock = ms.lock(jarSha, w.receipt());
        String lockText = Json.write(lock);
        Map<String, Object> receipt = Json.map("schema", 1L, "kind", "gaius-fabric-receipt", "ok", ok,
            "profile", profile.name, "mode", a[0], "status", status(ms, reader, ok && weave),
            "findings", Finding.toJson(all), "weaver", w.receipt(), "modsetHash", ms.modsetHash());
        if (o.containsKey("lock-in")) {
            String have = new String(Files.readAllBytes(Paths.get(o.get("lock-in"))), StandardCharsets.UTF_8);
            if (!have.equals(lockText)) {
                System.out.println("[fabric] ERROR lock-mismatch: the supplied lock differs from the lock computed from "
                    + "the current inputs");
                ok = false;
                receipt.put("ok", false);
            }
        }
        Files.write(outDir.resolve("receipt.json"), Json.write(receipt).getBytes(StandardCharsets.UTF_8));
        Files.write(outDir.resolve("mods.lock.json"), lockText.getBytes(StandardCharsets.UTF_8));
        printTable(ms, reader);
        if (!ok) {
            System.out.println("[fabric] FAILED: optional build refused; boot the original with `restore`");
            return 1;
        }
        if (weave) {
            Path outJar = Paths.get(need(o, "out-jar"));
            writeJar(outJar, entries, w.out);
            System.out.println("[fabric] wrote " + outJar + " sha256=" + Hash.sha256(outJar));
        }
        return 0;
    }

    /** Resolve a .mrpack offline into a directory of mod jars plus a lock; the weaver is then run on that directory. */
    static int mrpack(Map<String, String> o) throws IOException {
        Mrpack m = new Mrpack();
        Path outDir = Paths.get(o.getOrDefault("out", "fabric-out"));
        Files.createDirectories(outDir);
        m.load(Paths.get(need(o, "mrpack")), o.containsKey("cache") ? Paths.get(o.get("cache")) : null,
            Paths.get(need(o, "out-mods")));
        for (Finding f : m.findings) {
            System.out.println(f.line());
        }
        Files.write(outDir.resolve("mrpack.lock.json"), Json.write(m.json()).getBytes(StandardCharsets.UTF_8));
        System.out.println("[fabric] mrpack " + m.name + " " + m.versionId + ": " + m.resolved + " mod jar(s) resolved");
        return Finding.hasError(m.findings) ? 1 : 0;
    }

    static String need(Map<String, String> o, String k) {
        String v = o.get(k);
        if (v == null) {
            throw new IllegalArgumentException("missing --" + k);
        }
        return v;
    }

    /** Static part of the three-state table; the runtime part is filled in-game from dev.gaius.fabric.rt.Rt. */
    static List<Object> status(ModSet ms, MixinReader r, boolean woven) {
        List<Object> l = new ArrayList<>();
        for (ModJar m : ms.ordered) {
            int ok = 0;
            int total = 0;
            List<Object> inj = new ArrayList<>();
            for (Injection i : r.injections) {
                if (i.mod == m) {
                    total++;
                    if (i.hits > 0) {
                        ok++;
                    }
                    inj.add(i.json());
                }
            }
            List<Object> eps = new ArrayList<>();
            for (Map.Entry<String, List<String>> e : m.entrypoints.entrySet()) {
                for (String c : e.getValue()) {
                    eps.add(e.getKey() + ":" + c);
                }
            }
            l.add(Json.map("id", m.id, "version", m.version,
                "installed", woven ? "installed" : "planned",
                "injectionHit", ok + "/" + total,
                "behaviourVerified", "pending-runtime", "entrypoints", eps, "injections", inj));
        }
        return l;
    }

    static void printTable(ModSet ms, MixinReader r) {
        System.out.println("[fabric] mod                 installed  injections  behaviour");
        for (ModJar m : ms.ordered) {
            int ok = 0;
            int total = 0;
            for (Injection i : r.injections) {
                if (i.mod == m) {
                    total++;
                    ok += i.hits > 0 ? 1 : 0;
                    System.out.println("[fabric]   " + i.kindName() + " " + i.targetClass + "#" + i.selector
                        + " hits=" + i.hits + (i.optional ? " (optional)" : "") + " order=" + i.site);
                }
            }
            System.out.printf("[fabric] %-20s planned     %d/%d         pending-runtime%n", m.id, ok, total);
        }
    }

    static int restore(Map<String, String> o, Path jar, String sha) throws IOException {
        String lockFile = need(o, "lock-in");
        Map<String, Object> lock = Json.obj(Json.parse(new String(Files.readAllBytes(Paths.get(lockFile)),
            StandardCharsets.UTF_8)));
        String want = Json.str(Json.obj(lock.get("inputs")).get("clientJarSha256"));
        if (!sha.equals(want)) {
            System.out.println("[fabric] ERROR restore: input jar sha256 " + sha + " is not the one locked (" + want + ")");
            return 1;
        }
        Path out = Paths.get(need(o, "out-jar"));
        Files.copy(jar, out, java.nio.file.StandardCopyOption.REPLACE_EXISTING);
        System.out.println("[fabric] restored original boot jar " + out + " sha256=" + sha);
        return 0;
    }

    static void writeJar(Path out, Map<String, byte[]> orig, Map<String, byte[]> woven) throws IOException {
        TreeMap<String, byte[]> all = new TreeMap<>(orig);
        for (Map.Entry<String, byte[]> e : woven.entrySet()) {
            all.put(e.getKey() + ".class", e.getValue());
        }
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        try (ZipOutputStream z = new ZipOutputStream(bo)) {
            z.setLevel(Deflater.BEST_COMPRESSION);
            for (Map.Entry<String, byte[]> e : all.entrySet()) {
                ZipEntry ze = new ZipEntry(e.getKey());
                ze.setTime(0x21_0000_0000L / 1000 * 0 + 315532800000L); // 1980-01-01 UTC, fixed
                z.putNextEntry(ze);
                z.write(e.getValue());
                z.closeEntry();
            }
        }
        Files.write(out, bo.toByteArray());
    }
}
