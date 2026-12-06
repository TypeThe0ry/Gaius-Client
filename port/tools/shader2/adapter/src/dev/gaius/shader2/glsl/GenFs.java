// Original Gaius code (MIT). GAIUS_SHADER2 offline fullscreen translation entry point.
package dev.gaius.shader2.glsl;

import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.TreeMap;
import java.util.zip.ZipFile;

public final class GenFs {
    private static final String PROGRAM = "shaders/(?:world-?\\d+/)?(?:prepare|deferred|composite|final)\\d*";

    public static void main(String[] args) throws IOException {
        if (args.length != 2 || !Boolean.getBoolean("s2.fullscreen")) {
            throw new IllegalArgumentException("Usage: java -Ds2.fullscreen=true ...GenFs PACK.zip OUTPUT_DIR");
        }
        Path output = Path.of(args[1]);
        Files.createDirectories(output);
        try (var zip = new ZipFile(args[0])) {
            GlslPreprocessor.Loader loader = path -> {
                String entry = path.startsWith("/") ? path.substring(1) : path;
                try {
                    String source = read(zip, entry);
                    return source != null ? source : read(zip, "shaders/" + entry);
                } catch (IOException e) {
                    throw new UncheckedIOException(e);
                }
            };
            if (loader.load("/shaders/shaders.properties") != null) {
                var properties = GlslPreprocessor.forProperties(loader, macros(), new HashMap<>())
                    .process("/shaders/shaders.properties");
                Files.writeString(output.resolve("shaders.properties.active"), properties.code);
            }
            var programs = new TreeMap<String, Boolean>();
            zip.stream().map(entry -> entry.getName()).filter(name -> name.matches(PROGRAM + "(?:\\.fsh|(?:_[a-z])?\\.csh)"))
                .forEach(name -> programs.merge(name.replaceFirst("(?:_[a-z])?\\.[fc]sh$", ""),
                    name.endsWith(".csh"), Boolean::logicalOr));
            var index = new StringBuilder();
            for (var entry : programs.entrySet()) {
                String program = entry.getKey();
                Path stem = output.resolve(program);
                Files.createDirectories(stem.getParent());
                String status = entry.getValue() ? "compute" : "raster";
                if (status.equals("raster")) {
                    try {
                        translate(loader, program, true, stem);
                        translate(loader, program, false, stem);
                    } catch (RuntimeException e) {
                        Files.writeString(Path.of(stem + ".error.txt"), e.toString());
                        status = "translator";
                    }
                }
                index.append(program).append('\t').append(status).append('\n');
            }
            Files.writeString(output.resolve("programs.tsv"), index);
        }
    }

    private static String read(ZipFile zip, String path) throws IOException {
        var entry = zip.getEntry(path);
        if (entry == null) return null;
        try (var input = zip.getInputStream(entry)) {
            return new String(input.readAllBytes(), StandardCharsets.UTF_8);
        }
    }

    private static void translate(GlslPreprocessor.Loader loader, String program, boolean vertex, Path stem)
        throws IOException {
        String extension = vertex ? ".vsh" : ".fsh";
        String path = "/" + program + extension;
        if (vertex && loader.load(path) == null) {
            Files.writeString(Path.of(stem + extension + ".essl"), "");
            return;
        }
        var preprocessor = new GlslPreprocessor(loader, macros(), new HashMap<>());
        var result = preprocessor.process(path);
        if (!result.errors.isEmpty()) throw new IllegalArgumentException(path + " " + result.errors);
        var translated = GlslTranslator.translate(result.code.toString(), vertex, result.version,
            false, false, false, false, true, false);
        Files.writeString(Path.of(stem + extension + ".essl"), translated.source);
        if (!vertex) {
            // The preprocessor keeps original comments from active branches and includes separately.
            Files.writeString(Path.of(stem + ".fsh.comments"), String.join("\n", result.comments));
        }
    }

    private static Map<String, String> macros() {
        var macros = new LinkedHashMap<String, String>();
        macros.put("MC_VERSION", "260300");
        macros.put("MC_GL_VERSION", "330");
        macros.put("MC_GLSL_VERSION", "330");
        macros.put("IS_IRIS", "");
        macros.put("IRIS_VERSION", "10900");
        macros.put("MC_OLD_LIGHTING", "");
        String[] stages = {"NONE", "SKY", "SUNSET", "CUSTOM_SKY", "SUN", "MOON", "STARS", "VOID", "TERRAIN_SOLID",
            "TERRAIN_CUTOUT_MIPPED", "TERRAIN_CUTOUT", "ENTITIES", "BLOCK_ENTITIES", "DESTROY", "OUTLINE", "DEBUG",
            "HAND_SOLID", "TERRAIN_TRANSLUCENT", "TRIPWIRE", "PARTICLES", "CLOUDS", "RAIN_SNOW", "WORLD_BORDER", "HAND_TRANSLUCENT"};
        for (int i = 0; i < stages.length; i++) macros.put("MC_RENDER_STAGE_" + stages[i], Integer.toString(i));
        return macros;
    }
}
