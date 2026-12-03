import com.sun.source.util.JavacTask;
import java.io.IOException;
import java.net.URI;
import java.nio.file.*;
import java.security.MessageDigest;
import java.util.*;
import javax.lang.model.element.*;
import javax.tools.*;

/** Offline 26.3 recipe: java BrowserLogUtils263.java LOGGING_JAR SLF4J_API_JAR OUT_JAR. */
public final class BrowserLogUtils263 {
    private static final String LOG = "com.mojang.logging.LogUtils", MARKER = "org.slf4j.Marker";
    private static final Set<String> LOG_PINS = Set.of(
            "3c7ac9742fa98c773275379eb1046c048b5d2ee989152a8c69e7ba696c3f8538",
            "5d803eb7348a27468c6172daef2f0d77260dd63cde377ebfa73e36789ae8fcee");
    private static final Set<String> API_PINS = Set.of(
            "7b751d952061954d5abfed7181c1f645d336091b679891591d63329c622eb832");

    // SourceFile and LineNumberTable are part of the 26.3 class input. Keep the
    // release positions stable when formatting or changing the generator itself.
    private record Body(int line, String code) {}

    private static StringBuilder atLine(StringBuilder source, int line) {
        int next = 1 + (int) source.chars().filter(c -> c == '\n').count();
        if (line < next) throw new IllegalStateException("overlapping release line " + line);
        return source.append("\n".repeat(line - next));
    }

    // Read only the public API from the javac model. No source, decompiler, or reference overlay.
    private static void methods(StringBuilder text, TypeElement api, boolean marker) {
        for (var e : api.getEnclosedElements()) {
            if (e.getKind() != ElementKind.METHOD || !e.getModifiers().contains(Modifier.PUBLIC)) continue;
            var m = (ExecutableElement) e;
            String name = m.getSimpleName().toString();
            var args = m.getParameters();
            if (args.size() > 1) throw new IllegalStateException("unexpected API: " + m);
            String type = args.isEmpty() ? "" : args.getFirst().asType().toString();
            Body body = marker ? switch (name) {
                case "getName" -> new Body(59, "return name;");
                case "add" -> new Body(64, "");
                case "remove" -> new Body(67, "return false;");
                case "hasChildren" -> new Body(71, "return false;");
                case "hasReferences" -> new Body(75, "return false;");
                case "iterator" -> new Body(79, "return java.util.Collections.emptyIterator();");
                case "contains" -> type.equals(MARKER) ? new Body(83, "return equals(x);")
                        : new Body(87, "return name.equals(x);");
                case "equals" -> new Body(92, """
                        if (this == x) {
                            return true;
                        }
                        if (x == null || !(x instanceof org.slf4j.Marker)) {
                            return false;
                        }
                        return name.equals(((org.slf4j.Marker) x).getName());""");
                case "hashCode" -> new Body(103, "return name.hashCode();");
                default -> throw new IllegalStateException("unknown Marker method: " + m);
            } : switch (name) {
                case "isLoggerActive" -> new Body(33, "return true;");
                case "configureRootLoggingLevel" -> new Body(38, ""); // Browser console policy is set by the host.
                case "defer" -> new Body(41, "return x.get();");
                case "getLogger" -> new Body(45, "return org.slf4j.LoggerFactory.getLogger(FALLBACK_LOGGER_NAME);");
                default -> throw new IllegalStateException("unknown logging method: " + m);
            };
            atLine(text, body.line()).append(marker ? "@Override public " : "public static ").append(m.getReturnType()).append(' ')
                .append(name).append('(').append(type.isEmpty() ? "" : type + " x").append(") {")
                .append(body.code()).append("}\n");
        }
    }

    private static JavaFileObject source(String name, String code) {
        return new SimpleJavaFileObject(URI.create("string:///" + name.replace('.', '/') + ".java"),
                JavaFileObject.Kind.SOURCE) {
            @Override public CharSequence getCharContent(boolean ignoreEncodingErrors) { return code; }
        };
    }

    private static void compile(Path logging, Path slf4j, Path out) throws IOException {
        var compiler = ToolProvider.getSystemJavaCompiler();
        try (var files = compiler.getStandardFileManager(null, Locale.ROOT, null)) {
            files.setLocationFromPaths(StandardLocation.CLASS_PATH, List.of(logging, slf4j));
            files.setLocationFromPaths(StandardLocation.SOURCE_PATH, List.of());
            files.setLocationFromPaths(StandardLocation.CLASS_OUTPUT, List.of(out));
            var options = List.of("-proc:none", "--release", "21", "-g:source,lines", "-nowarn");
            var probe = (JavacTask) compiler.getTask(null, files, null, options, null,
                    List.of(source("ApiProbe", "class ApiProbe {}")));
            probe.analyze();
            var elements = probe.getElements();
            var log = elements.getTypeElement(LOG);
            var marker = elements.getTypeElement(MARKER);
            var code = new StringBuilder("package ").append(elements.getPackageOf(log)).append(";\n")
                    .append("public class ").append(log.getSimpleName()).append(" {\n");
            atLine(code, 24);
            for (var e : log.getEnclosedElements()) {
                if (e.getKind() != ElementKind.FIELD || !e.getModifiers().contains(Modifier.PUBLIC)) continue;
                var field = (VariableElement) e;
                String value = field.getConstantValue() != null ? elements.getConstantExpression(field.getConstantValue())
                        : "new GaiusMarker(FATAL_MARKER_ID)";
                code.append("public static final ").append(field.asType()).append(' ').append(field.getSimpleName())
                        .append('=').append(value).append(";\n");
            }
            code.append("private static final String FALLBACK_LOGGER_NAME = \"Minecraft\";\n");
            atLine(code, 29).append("public LogUtils() {\n}\n");
            methods(code, log, false);
            code.append("private static final class GaiusMarker implements ").append(marker.getQualifiedName())
                .append(" { private static final long serialVersionUID = 1L; private final String name;\n");
            atLine(code, 54).append("GaiusMarker(String label) {\nname=label;\n}\n");
            methods(code, marker, true);
            atLine(code, 108).append("@Override public String toString() { return name; } }}");
            if (!compiler.getTask(null, files, null, options, null, List.of(source(LOG, code.toString()))).call())
                throw new IOException("browser logging compilation failed");
        }
    }

    private static void snapshot(Path in, Path copy, Set<String> pins) throws Exception {
        byte[] data = Files.readAllBytes(in);
        if (!pins.contains(HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(data))))
            throw new IOException("wrong SHA-256: " + in);
        Files.write(copy, data, StandardOpenOption.CREATE_NEW);
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 3) throw new IllegalArgumentException("expected LOGGING_JAR SLF4J_API_JAR OUT_JAR");
        Path logging = Path.of(args[0]), api = Path.of(args[1]), output = Path.of(args[2]).toAbsolutePath();
        if (Files.exists(output) && (Files.isSameFile(output, logging) || Files.isSameFile(output, api)))
            throw new IOException("output aliases an input");
        Files.createDirectories(output.getParent());
        Path scratch = Files.createTempDirectory(output.getParent(), ".browser-logutils-");
        try {
            Path staged = scratch.resolve("logging.jar"), slf4j = scratch.resolve("api.jar");
            snapshot(logging, staged, LOG_PINS);
            snapshot(api, slf4j, API_PINS);
            Path classes = Files.createDirectory(scratch.resolve("classes"));
            compile(staged, slf4j, classes);
            String base = LOG.replace('.', '/');
            var jar = java.util.spi.ToolProvider.findFirst("jar").orElseThrow();
            if (jar.run(System.out, System.err, "--update", "--file", staged.toString(),
                    "--date=2000-01-01T00:00:00Z", "-C", classes.toString(), base + ".class",
                    "-C", classes.toString(), base + "$GaiusMarker.class") != 0)
                throw new IOException("could not write logging overlay");
            Files.move(staged, output, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            try (var paths = Files.walk(scratch)) {
                for (var path : paths.sorted(Comparator.reverseOrder()).toList()) Files.delete(path);
            }
        }
    }
}
