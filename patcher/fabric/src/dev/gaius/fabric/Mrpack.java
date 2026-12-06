package dev.gaius.fabric;

import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/**
 * Modrinth .mrpack import: reads modrinth.index.json, keeps client-side mod files, and resolves each one without the
 * network from the pack's overrides or a local cache directory (files named by their sha512). Every file is checked
 * against the index hashes; what cannot be resolved is listed with its download URLs so the user fetches it knowingly.
 * Produces a directory of mod jars for the weaver and a lock of the pack contents.
 */
final class Mrpack {
    final List<Finding> findings = new ArrayList<>();
    final List<Object> files = new ArrayList<>();
    String name = "";
    String versionId = "";
    Map<String, String> dependencies = new TreeMap<>();
    int resolved;

    static String digest(String alg, byte[] b) {
        try {
            return Hash.hex(MessageDigest.getInstance(alg).digest(b));
        } catch (java.security.NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }

    void load(Path pack, Path cacheDir, Path outMods) throws IOException {
        Files.createDirectories(outMods);
        try (ZipFile z = new ZipFile(pack.toFile())) {
            ZipEntry ie = z.getEntry("modrinth.index.json");
            if (ie == null) {
                findings.add(new Finding(Finding.Sev.ERROR, "mrpack-index", null, "no modrinth.index.json in the pack"));
                return;
            }
            Map<String, Object> idx;
            try (InputStream in = z.getInputStream(ie)) {
                idx = Json.obj(Json.parse(new String(in.readAllBytes(), StandardCharsets.UTF_8)));
            }
            if (idx == null || !(idx.get("formatVersion") instanceof Long) || ((Long) idx.get("formatVersion")) != 1L
                || !"minecraft".equals(Json.str(idx.get("game")))) {
                findings.add(new Finding(Finding.Sev.ERROR, "mrpack-format", null, "unsupported mrpack index (need formatVersion 1, game minecraft)"));
                return;
            }
            name = String.valueOf(idx.get("name"));
            versionId = String.valueOf(idx.get("versionId"));
            Map<String, Object> deps = Json.obj(idx.get("dependencies"));
            if (deps != null) {
                for (Map.Entry<String, Object> d : deps.entrySet()) {
                    dependencies.put(d.getKey(), String.valueOf(d.getValue()));
                    if (d.getKey().equals("forge") || d.getKey().equals("neoforge") || d.getKey().equals("quilt-loader")) {
                        findings.add(new Finding(Finding.Sev.ERROR, "mrpack-loader", null, "pack needs " + d.getKey()
                            + "; only Fabric packs are supported"));
                    }
                }
            }
            List<Object> list = Json.arr(idx.get("files"));
            if (list == null) {
                list = new ArrayList<>();
            }
            for (Object o : list) {
                Map<String, Object> f = Json.obj(o);
                String path = Json.str(f.get("path"));
                if (path == null || path.startsWith("/") || path.contains("..") || path.contains("\\")) {
                    findings.add(new Finding(Finding.Sev.ERROR, "mrpack-path", null, "unsafe path in index: " + path));
                    continue;
                }
                Map<String, Object> env = Json.obj(f.get("env"));
                if (env != null && "unsupported".equals(Json.str(env.get("client")))) {
                    continue;
                }
                Map<String, Object> hs = Json.obj(f.get("hashes"));
                String sha512 = hs == null ? null : Json.str(hs.get("sha512"));
                String sha1 = hs == null ? null : Json.str(hs.get("sha1"));
                List<Object> urls = Json.arr(f.get("downloads"));
                if (sha512 == null || sha1 == null) {
                    findings.add(new Finding(Finding.Sev.ERROR, "mrpack-hash", null, path + " has no sha1/sha512"));
                    continue;
                }
                if (!path.startsWith("mods/") || !path.endsWith(".jar")) {
                    files.add(Json.map("path", path, "sha512", sha512, "state", "not-a-mod-jar-ignored"));
                    continue;
                }
                byte[] data = null;
                String from = null;
                Path cached = cacheDir == null ? null : cacheDir.resolve(sha512);
                if (cached != null && Files.isRegularFile(cached)) {
                    data = Files.readAllBytes(cached);
                    from = "cache";
                } else {
                    ZipEntry oe = z.getEntry("client-overrides/" + path);
                    if (oe == null) {
                        oe = z.getEntry("overrides/" + path);
                    }
                    if (oe != null) {
                        try (InputStream in = z.getInputStream(oe)) {
                            data = in.readAllBytes();
                        }
                        from = "pack-override";
                    }
                }
                if (data == null) {
                    findings.add(new Finding(Finding.Sev.ERROR, "mrpack-unresolved", null, path + " is not in the pack or the cache "
                        + "(sha512 " + sha512.substring(0, 16) + "...); download it from " + urls + " into the cache as "
                        + "its sha512 and run again"));
                    files.add(Json.map("path", path, "sha512", sha512, "state", "unresolved", "downloads", urls));
                    continue;
                }
                if (!digest("SHA-512", data).equals(sha512) || !digest("SHA-1", data).equals(sha1)) {
                    findings.add(new Finding(Finding.Sev.ERROR, "mrpack-hash-mismatch", null, path + " from " + from
                        + " does not match the index hashes"));
                    files.add(Json.map("path", path, "sha512", sha512, "state", "hash-mismatch"));
                    continue;
                }
                String leaf = path.substring(path.lastIndexOf('/') + 1);
                Files.write(outMods.resolve(leaf), data);
                resolved++;
                files.add(Json.map("path", path, "sha512", sha512, "sha1", sha1, "state", "resolved", "source", from));
            }
        }
    }

    Map<String, Object> json() {
        return Json.map("schema", 1L, "kind", "gaius-fabric-mrpack-lock", "name", name, "versionId", versionId,
            "dependencies", new TreeMap<String, Object>(dependencies), "files", files, "resolved", (long) resolved);
    }
}
