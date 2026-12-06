package dev.gaius.shader2.glsl;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.zip.ZipFile;

/** Original Gaius test driver: preprocess + translate one pack program pair and print the ESSL. */
public final class GenDemo {
    public static void main(String[] args) throws IOException {
        String zip = args[0], base = args[1];
        try (ZipFile z = new ZipFile(zip)) {
            GlslPreprocessor.Loader loader = path -> {
                try {
                    var e = z.getEntry(path.startsWith("/") ? path.substring(1) : path);
                    if (e == null) e = z.getEntry("shaders" + (path.startsWith("/") ? path : "/" + path));
                    return e == null ? null : new String(z.getInputStream(e).readAllBytes(), StandardCharsets.UTF_8);
                } catch (IOException ex) {
                    throw new RuntimeException(ex);
                }
            };
            Map<String, String> macros = new LinkedHashMap<>();
            macros.put("MC_VERSION", "260300"); macros.put("MC_GL_VERSION", "330"); macros.put("MC_GLSL_VERSION", "330");
            macros.put("IS_IRIS", ""); macros.put("IRIS_VERSION", "10900"); macros.put("MC_OLD_LIGHTING", "");
            String[] stages = {"NONE", "SKY", "SUNSET", "CUSTOM_SKY", "SUN", "MOON", "STARS", "VOID", "TERRAIN_SOLID",
                "TERRAIN_CUTOUT_MIPPED", "TERRAIN_CUTOUT", "ENTITIES", "BLOCK_ENTITIES", "DESTROY", "OUTLINE", "DEBUG",
                "HAND_SOLID", "TERRAIN_TRANSLUCENT", "TRIPWIRE", "PARTICLES", "CLOUDS", "RAIN_SNOW", "WORLD_BORDER", "HAND_TRANSLUCENT"};
            for (int i = 0; i < stages.length; i++) macros.put("MC_RENDER_STAGE_" + stages[i], Integer.toString(i));
            for (String ext : new String[] {".vsh", ".fsh"}) {
                var pp = new GlslPreprocessor(loader, new LinkedHashMap<>(macros), new HashMap<>());
                var r = pp.process("/" + base + ext);
                boolean vertex = ext.equals(".vsh");
                var out = GlslTranslator.translate(r.code.toString(), vertex, r.version, true, false, false, false, true, Boolean.getBoolean("s2.instanced"));
                Path dest = Path.of(args[2] + ext + ".essl");
                Files.writeString(dest, out.source);
                System.out.println(base + ext + " errors=" + r.errors + " notes=" + out.notes.size() + " bytes=" + out.source.length());
                out.notes.stream().limit(8).forEach(n -> System.out.println("  note: " + n));
            }
        }
    }
}
