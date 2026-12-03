package dev.gaius.tools;

import static dev.gaius.tools.patches.support.ClientPatchSupport.find;
import static dev.gaius.tools.patches.support.ClientPatchSupport.read;

import dev.gaius.tools.patches.render.RenderPatches;
import it.unimi.dsi.fastutil.longs.LongOpenHashSet;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.Queue;
import java.util.concurrent.atomic.AtomicReference;
import java.util.concurrent.locks.ReentrantLock;
import java.util.function.Consumer;
import net.minecraft.client.RotatingSectionStorage;
import net.minecraft.client.renderer.SectionOcclusionGraph;
import net.minecraft.client.renderer.ViewArea;
import net.minecraft.client.renderer.chunk.CompiledSectionMesh;
import net.minecraft.client.renderer.chunk.SectionMesh;
import net.minecraft.client.renderer.chunk.SectionRenderDispatcher;
import net.minecraft.client.renderer.chunk.SectionRenderDispatcher.RenderSection;
import net.minecraft.client.renderer.culling.Frustum;
import net.minecraft.core.Direction;
import net.minecraft.core.SectionPos;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.phys.Vec3;
import org.joml.Matrix4f;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.MethodInsnNode;

/** Runs real 26.3 graph bytecode on headless fixture worlds, with test-only counters. */
public final class SectionOcclusionLookupTest {
    private static final String GRAPH = "net/minecraft/client/renderer/SectionOcclusionGraph";
    private static final String SECTION = "Lnet/minecraft/client/renderer/chunk/SectionRenderDispatcher$RenderSection;";
    private static final String STORAGE = "net/minecraft/client/RotatingSectionStorage";
    private static final String TEST = "dev/gaius/tools/SectionOcclusionLookupTest";
    private static final List<String> CASES = List.of("open-smart", "mixed-rotated-smart", "no-smart");
    private static int relatives, storageReads, rayReads, mapReads, directionChecks;

    public static void main(String[] args) throws Exception {
        if (args[0].equals("fixture")) {
            for (String scenario : CASES) fixture(Path.of(args[1]), scenario);
            return;
        }
        // The driver uses the same patch pipeline entry point for both variants.
        Path dir = Path.of(args[1]);
        for (boolean patched : new boolean[] {false, true}) {
            Path classes = dir.resolve(patched ? "patched" : "baseline");
            Path graphPath = classes.resolve(GRAPH + ".class");
            RenderPatches.patchSectionOcclusionGraphBrowserMovementRefresh(args[0], graphPath, patched);
            ClassNode graph = read(graphPath);
            count(graph, "getRelativeFrom", "(J" + SECTION + "Lnet/minecraft/core/Direction;)" + SECTION,
                    "relative");
            // The only headless substitution in traversal: the browser's native config cannot
            // run on the JVM. Delegate to the same fixture mesh relation without memoization.
            int faceHooks = 0;
            for (var method : graph.methods) {
                for (var insn : method.instructions) {
                    if (insn instanceof MethodInsnNode call && call.name.equals("facesCanSeeEachOther")
                            && call.owner.equals("dev/gaius/browser/BrowserSectionVisibilityFastPath")) {
                        call.owner = TEST;
                        faceHooks++;
                    }
                }
            }
            require(faceHooks == 1, "missing browser face hook");
            write(classes, graph);
            ClassNode storage = read(args[0], STORAGE + ".class");
            count(storage, "getValue", "(III)L" + STORAGE + "$Value;", "storage");
            count(storage, "getValueAt", "(Lnet/minecraft/core/BlockPos;)L" + STORAGE + "$Value;", "ray");
            write(classes, storage);
            ClassNode map = read(args[0], GRAPH + "$SectionToNodeMap.class");
            count(map, "get", "(" + SECTION + ")L" + GRAPH + "$Node;", "map");
            write(classes, map);
            ClassNode node = read(args[0], GRAPH + "$Node.class");
            count(node, "hasDirection", "(Lnet/minecraft/core/Direction;)Z", "direction");
            write(classes, node);
            var child = new ProcessBuilder(Path.of(System.getProperty("java.home"), "bin", "java").toString(),
                    "-Xverify:all", "-cp", classes + java.io.File.pathSeparator + System.getProperty("java.class.path"),
                    SectionOcclusionLookupTest.class.getName(), "fixture", classes.toString()).inheritIO().start();
            require(child.waitFor() == 0, "fixture JVM failed: " + classes);
        }
        for (String scenario : CASES) {
            Path before = dir.resolve("baseline").resolve(scenario);
            Path after = dir.resolve("patched").resolve(scenario);
            require(Files.mismatch(Path.of(before + ".state"), Path.of(after + ".state")) == -1,
                    scenario + " traversal state or visible order changed");
            int[] a = counts(before), b = counts(after);
            boolean smart = !scenario.equals("no-smart");
            require(smart ? a[0] > b[0] && a[1] > b[1] : a[0] == b[0] && a[1] == b[1],
                    scenario + " unexpected relative/storage count");
            require(a[2] == b[2] && a[3] == b[3] && a[3] > 0, scenario + " ray/map work changed");
            require(!scenario.equals("mixed-rotated-smart") || a[2] > 0, "mixed fixture missed ray path");
            require(smart ? b[4] == a[0] : a[4] == 0 && b[4] == 0, scenario + " unexpected direction checks");
            System.out.printf("%s relative=%d->%d rotating=%d->%d ray=%d->%d nodeMap=%d->%d direction=%d->%d parity=PASS%n",
                    scenario, a[0], b[0], a[1], b[1], a[2], b[2], a[3], b[3], a[4], b[4]);
        }
    }

    private static int[] counts(Path file) throws Exception {
        return Arrays.stream(Files.readString(Path.of(file + ".counts")).split(" "))
                .mapToInt(Integer::parseInt).toArray();
    }

    private static void count(ClassNode node, String name, String desc, String counter) {
        var method = find(node, name, desc);
        method.instructions.insert(new MethodInsnNode(Opcodes.INVOKESTATIC, TEST, counter, "()V", false));
    }

    private static void write(Path root, ClassNode node) throws Exception {
        ClassWriter writer = new ClassWriter(0); // stack-neutral call; existing frames remain valid
        node.accept(writer);
        Path file = root.resolve(node.name + ".class");
        Files.createDirectories(file.getParent());
        Files.write(file, writer.toByteArray());
    }

    public static void relative() { relatives++; }
    public static void storage() { storageReads++; }
    public static void ray() { rayReads++; }
    public static void map() { mapReads++; }
    public static void direction() { directionChecks++; }

    public static boolean facesCanSeeEachOther(SectionMesh mesh, Direction from, Direction to) {
        return mesh != null && mesh.facesCanSeeEachother(from, to);
    }

    @SuppressWarnings("unchecked")
    private static void fixture(Path output, String scenario) throws Exception {
        boolean mixed = scenario.startsWith("mixed");
        SectionOcclusionGraph graph = new SectionOcclusionGraph();
        // Skip live client/GPU setup; real RenderSection/RotatingSectionStorage constructors
        // and methods still run, including a storage rotation for the mixed scenario.
        Field unsafeField = field(sun.misc.Unsafe.class, "theUnsafe");
        var unsafe = (sun.misc.Unsafe) unsafeField.get(null);
        var dispatcher = (SectionRenderDispatcher) unsafe.allocateInstance(SectionRenderDispatcher.class);
        field(SectionRenderDispatcher.class, "copyLock").set(dispatcher, new ReentrantLock());
        field(SectionRenderDispatcher.class, "chunkUberBuffers").set(dispatcher, Map.of());
        var view = (ViewArea) unsafe.allocateInstance(ViewArea.class);
        int radius = mixed ? 7 : 3;
        var sections = new RotatingSectionStorage<RenderSection>(radius, -1, 1,
                (index, pos) -> dispatcher.new RenderSection(index, pos));
        field(ViewArea.class, "sections").set(view, sections);
        field(ViewArea.class, "minY").setInt(view, -16);
        field(ViewArea.class, "maxY").setInt(view, 31);
        var center = SectionPos.of(mixed ? -4 : 0, 0, mixed ? 3 : 0);
        sections.repositionCenter(SectionPos.of(0, 0, 0));
        if (mixed) sections.repositionCenter(center);
        graph.waitAndReset(view);

        var loaded = new LongOpenHashSet();
        var empty = new LongOpenHashSet();
        Field meshField = field(RenderSection.class, "sectionMesh");
        for (var section : sections) {
            long pos = section.getSectionNode();
            int x = SectionPos.x(pos) - center.x(), z = SectionPos.z(pos) - center.z();
            int y = SectionPos.y(pos);
            if (!mixed || (x != 0 || z != 1)) loaded.add(ChunkPos.fromSectionNode(pos));
            if (mixed && Math.floorMod(x - 3 * y + 7 * z, 13) == 5) {
                empty.add(pos);
            } else {
                SectionMesh mesh = mixed && Math.floorMod(x + 2 * y - z, 7) == 2
                        ? (from, to) -> from.getOpposite() == to : CompiledSectionMesh.EMPTY;
                ((AtomicReference<SectionMesh>) meshField.get(section)).set(mesh);
            }
        }
        var state = ((AtomicReference<?>) field(graph.getClass(), "currentGraph").get(graph)).get();
        var storage = field(state.getClass(), "storage").get(state);
        var nodeMap = field(storage.getClass(), "sectionToNodeMap").get(storage);
        var nodes = (Object[]) field(nodeMap.getClass(), "nodes").get(nodeMap);
        Class<?> nodeType = nodes.getClass().getComponentType();
        var queue = new ArrayDeque<>();
        var seed = nodeType.getDeclaredConstructor(RenderSection.class, Direction.class, int.class);
        seed.setAccessible(true);
        var start = sections.getValue(center.asLong());
        Object first = seed.newInstance(start, null, 0);
        queue.add(first);
        nodes[field(RenderSection.class, "index").getInt(start)] = first;
        var visitOrder = new ArrayList<Long>();
        Consumer<RenderSection> visit = s -> visitOrder.add(s.getSectionNode());
        var run = graph.getClass().getDeclaredMethod("runUpdates", storage.getClass(), Vec3.class, Queue.class,
                boolean.class, Consumer.class, LongOpenHashSet.class, LongOpenHashSet.class);
        run.setAccessible(true);
        var camera = Vec3.atCenterOf(center.center());
        relatives = storageReads = rayReads = mapReads = directionChecks = 0;
        run.invoke(graph, storage, camera, queue, !scenario.equals("no-smart"), visit, empty, loaded);
        Files.writeString(output.resolve(scenario + ".counts"),
                relatives + " " + storageReads + " " + rayReads + " " + mapReads + " " + directionChecks);
        require(queue.isEmpty() && visitOrder.size() > 1, scenario + " did not traverse");

        // Compare final frustum output order as well as traversal insert order and all node masks.
        var visible = new ArrayList<RenderSection>();
        var nearby = new ArrayList<RenderSection>();
        var frustum = new Frustum(new Matrix4f(), new Matrix4f().scaling(1f / 256));
        frustum.prepare(camera.x, camera.y, camera.z);
        graph.addSectionsInFrustum(frustum, visible, nearby);
        require(visible.size() == visitOrder.size(), scenario + " expected the test frustum to see all inserts");
        var waiting = field(storage.getClass(), "sectionsWaitingForChunkLoads").get(storage);
        require(!mixed || !((Map<?, ?>) waiting).isEmpty(), "mixed fixture missed unloaded path");
        var snapshot = new ArrayList<String>();
        snapshot.add(visitOrder.toString());
        snapshot.add(visible.stream().map(RenderSection::getSectionNode).toList().toString());
        snapshot.add(nearby.stream().map(RenderSection::getSectionNode).toList().toString());
        snapshot.add(waiting.toString());
        for (Object node : nodes) {
            snapshot.add(node == null ? "-" : field(nodeType, "directions").getByte(node) + ":"
                    + field(nodeType, "sourceDirections").getByte(node) + ":" + field(nodeType, "step").getInt(node));
        }
        Files.write(output.resolve(scenario + ".state"), snapshot);
    }

    private static Field field(Class<?> owner, String name) throws Exception {
        Field field = owner.getDeclaredField(name);
        field.setAccessible(true);
        return field;
    }

    private static void require(boolean ok, String message) {
        if (!ok) throw new AssertionError(message);
    }
}
