import java.nio.file.Path;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.Map;

/** Exercise only the public build's fetch, staging and named-client steps. */
class StageClientInputs {
    public static void main(String[] argv) {
        Path source = Path.of(argv[0]).toAbsolutePath();
        Path output = Path.of(argv[1]).toAbsolutePath();
        var args = GaiusPatcher.Args.parse(Arrays.copyOfRange(argv, 2, argv.length));
        String version = args.positional.getFirst();
        var fetched = GaiusPatcher.Fetch.collect(args, false);
        Path tool = output.resolve("tool");
        GaiusPatcher.Build.stageSourceTree(source, tool, fetched, output.resolve("empty-tools"), version, null);
        var bash = GaiusPatcher.Tools.Shell.find();
        GaiusPatcher.Build.prepareNamedClient(bash, tool, version, Path.of(System.getProperty("java.home")),
                output.resolve("remap.log"), GaiusPatcher.Build.toolEnvironment(args, bash.resolvePython(tool)));
    }
}

/** Run the two input producers against shell fixtures, not TeaVM. */
class PrepareWasmInputs {
    public static void main(String[] argv) {
        Path output = Path.of(argv[0]).toAbsolutePath();
        Path build = output.resolve("build");
        var release = new LinkedHashMap<>(Map.of("GAIUS_BUILD_ROOT", build.toString(),
                "GAIUS_DIST_DIRECTORY", output.resolve("dist").toString(),
                "GAIUS_OVERLAY_DIRECTORY", build.resolve("overlays").toString()));
        GaiusPatcher.Build.prepareWasmInputs(GaiusPatcher.Tools.Shell.find(), output.resolve("tool"),
                "26.3", output, build, release);
        System.out.println(GaiusPatcher.Json.compact(release));
    }
}
