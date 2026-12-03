import dev.gaius.tools.PatchTargets;
import java.util.zip.ZipFile;

// Read only one frozen target from the verified local client. This produces metadata, not classes.
public final class LegacyManifestTarget {
    public static void main(String[] args) throws Exception {
        try (var jar = new ZipFile(args[0])) {
            var entries = jar.stream().map(entry -> entry.getName())
                    .filter(name -> name.endsWith(".class")).sorted().toList();
            // This position is scoped to the official 26.3 client pin checked by local-metadata.py.
            var target = entries.get(2572);
            try (var input = jar.getInputStream(jar.getEntry(target))) {
                var node = PatchTargets.read(input.readAllBytes());
                var method = node.methods.get(6);
                System.out.println(node.name + "\t" + method.name + "\t" + method.desc + "\t"
                        + PatchTargets.methodHash(method));
            }
        }
    }
}
