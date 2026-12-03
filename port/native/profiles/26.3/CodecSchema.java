import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.mojang.serialization.Codec;
import com.mojang.serialization.DynamicOps;
import com.mojang.serialization.JsonOps;
import com.mojang.serialization.MapCodec;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.function.Function;
import java.util.function.Predicate;
import java.util.stream.Collectors;
import java.util.stream.Stream;
import net.minecraft.SharedConstants;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;
import net.minecraft.world.level.levelgen.feature.Feature;
import net.minecraft.world.level.levelgen.placement.PlacedFeature;

/** Offline probe for the FEATURES program validator's SchemaRow interface. */
class CodecSchema {
    private static class Evidence {
        int observations;
        final Set<String> allowed = new TreeSet<>();
        final Map<String, Boolean> removalFails = new HashMap<>();

        void sample(JsonObject object, String discriminator, Predicate<JsonObject> accepts) {
            observations++;
            for (String key : object.keySet()) {
                if (key.equals(discriminator)) continue;
                allowed.add(key);
                JsonObject reduced = object.deepCopy();
                reduced.remove(key);
                removalFails.merge(key, !accepts.test(reduced), Boolean::logicalAnd);
            }
        }
    }

    private record Entry(String group, MapCodec<?> codec, Evidence evidence) {}
    private final Map<String, List<Entry>> byId = new HashMap<>();
    private final Map<String, List<Evidence>> rows = new TreeMap<>();
    private final Evidence placed = new Evidence();
    private final DynamicOps<JsonElement> decodeOps;
    private final DynamicOps<JsonElement> encodeOps;

    private CodecSchema(HolderLookup.Provider registries) {
        decodeOps = registries.createSerializationContext(JsonOps.INSTANCE);
        // Omitting this single lookup makes RegistryFileCodec encode holder values inline.
        // Other references (including placed/configured features) retain their identifiers.
        encodeOps = HolderLookup.Provider.create(registries.listRegistries()
                .filter(registry -> !registry.key().equals(Registries.BLOCK_STATE_PROVIDER)))
                .createSerializationContext(JsonOps.INSTANCE);
        register("feature", BuiltInRegistries.FEATURE_TYPE, c -> c);
        register("placement", BuiltInRegistries.PLACEMENT_MODIFIER_TYPE, c -> c);
        register("provider", BuiltInRegistries.BLOCK_STATE_PROVIDER_TYPE, c -> c);
        register("provider", BuiltInRegistries.FLOAT_PROVIDER_TYPE, c -> c);
        register("provider", BuiltInRegistries.INT_PROVIDER_TYPE, c -> c);
        register("provider", BuiltInRegistries.HEIGHT_PROVIDER_TYPE, t -> t.codec());
        register("predicate", BuiltInRegistries.BLOCK_PREDICATE_TYPE, t -> t.codec());
        register("decorator", BuiltInRegistries.TREE_DECORATOR_TYPE, t -> t.codec());
        register("placer", BuiltInRegistries.TRUNK_PLACER_TYPE, t -> t.codec());
        register("placer", BuiltInRegistries.ROOT_PLACER_TYPE, t -> t.codec());
        register("placer", BuiltInRegistries.FOLIAGE_PLACER_TYPE, t -> t.codec());
        register("size", BuiltInRegistries.FEATURE_SIZE_TYPE, t -> t.codec());
        register("rule_test", BuiltInRegistries.RULE_TEST, t -> t.codec());
        rows.put("root placed_feature", List.of(placed));
    }

    private <T> void register(String group, Registry<T> registry, Function<T, MapCodec<?>> getCodec) {
        registry.entrySet().forEach(pair -> {
            String id = pair.getKey().identifier().toString();
            MapCodec<?> codec = getCodec.apply(pair.getValue());
            Evidence evidence = new Evidence();
            codec.keys(decodeOps).map(key -> decodeOps.getStringValue(key).getOrThrow())
                    .forEach(evidence.allowed::add);
            evidence.allowed.remove(discriminator(group));
            byId.computeIfAbsent(id, unused -> new ArrayList<>()).add(new Entry(group, codec, evidence));
            rows.computeIfAbsent(group + " " + id, unused -> new ArrayList<>()).add(evidence);
        });
    }

    private static String discriminator(String group) {
        return group.equals("rule_test") ? "predicate_type" : "type";
    }

    private void visit(JsonElement node) {
        if (node.isJsonArray()) {
            node.getAsJsonArray().forEach(this::visit);
        } else if (node.isJsonObject()) {
            JsonObject object = node.getAsJsonObject();
            for (String key : List.of("type", "predicate_type")) {
                JsonElement tag = object.get(key);
                if (tag == null || !tag.isJsonPrimitive() || !tag.getAsJsonPrimitive().isString()) continue;
                for (Entry entry : byId.getOrDefault(tag.getAsString(), List.of())) {
                    if (!key.equals(discriminator(entry.group()))) continue;
                    Predicate<JsonObject> accepts = value -> entry.codec().codec().parse(decodeOps, value).isSuccess();
                    if (accepts.test(object)) entry.evidence().sample(object, key, accepts);
                }
            }
            object.asMap().values().forEach(this::visit);
        }
    }

    private static String quoted(String key) {
        if (!key.matches("[a-z0-9_./:-]+")) throw new IllegalArgumentException("unexpected schema name: " + key);
        return "\"" + key + "\"";
    }

    private void write(Path dest) throws Exception {
        StringBuilder text = new StringBuilder("// Generated locally from the 26.3 codecs.\n"
                + "use super::schema::SchemaRow;\n\n#[rustfmt::skip]\npub(super) static SCHEMAS: &[SchemaRow] = &[\n");
        rows.forEach((key, families) -> {
            String[] names = key.split(" ", 2);
            List<Evidence> observed = families.stream().filter(e -> e.observations > 0).toList();
            int count = names[0].equals("root") ? 0 : observed.stream().mapToInt(e -> e.observations).sum();
            String fields = families.stream().flatMap(e -> e.allowed.stream()).distinct().sorted().map(field -> {
                boolean required = !observed.isEmpty() && observed.stream()
                        .allMatch(e -> e.removalFails.getOrDefault(field, false));
                return "(" + quoted(field) + ", " + required + ")";
            }).collect(Collectors.joining(", "));
            text.append("    (").append(quoted(names[0])).append(", ").append(quoted(names[1]))
                    .append(", ").append(count).append(", &[").append(fields).append("]),\n");
        });
        Files.writeString(dest, text.append("];\n"));
    }

    private <T> void scan(Registry<T> registry, Codec<T> codec, boolean placedRoot) {
        if (registry.size() == 0) throw new IllegalStateException("empty registry " + registry.key());
        for (T value : registry) {
            JsonObject tree = codec.encodeStart(encodeOps, value).getOrThrow().getAsJsonObject();
            if (placedRoot) {
                codec.parse(decodeOps, tree).getOrThrow();
                placed.sample(tree, "", obj -> codec.parse(decodeOps, obj).isSuccess());
            }
            visit(tree);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var resources = new MultiPackResourceManager(PackType.SERVER_DATA,
                List.of(ServerPacksSource.createVanillaPackSource().fullResources()))) {
            var builtin = RegistryAccess.fromRegistryOfRegistries(BuiltInRegistries.REGISTRY);
            TagLoader.loadTagsForExistingRegistries(resources, builtin).forEach(Registry.PendingTags::apply);
            var world = RegistryDataLoader.load(resources, builtin.listRegistries().toList(),
                    RegistryDataLoader.WORLD_REGISTRIES, Runnable::run).join();
            var probe = new CodecSchema(HolderLookup.Provider.create(
                    Stream.concat(builtin.listRegistries(), world.listRegistries())));
            var features = world.lookupOrThrow(Registries.FEATURE);
            probe.scan(features, Feature.DIRECT_CODEC, false);
            probe.scan(world.lookupOrThrow(Registries.PLACED_FEATURE), PlacedFeature.DIRECT_CODEC, true);
            probe.write(Path.of(args[0]));
            System.out.printf("features=%d placed=%d schema_rows=%d%n", features.size(), probe.placed.observations,
                    probe.rows.size());
        }
    }
}
