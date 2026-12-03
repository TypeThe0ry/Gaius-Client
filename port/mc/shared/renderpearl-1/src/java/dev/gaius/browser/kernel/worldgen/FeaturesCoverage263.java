package dev.gaius.browser.kernel.worldgen;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Set;
import java.util.TreeSet;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.levelgen.NoiseBasedChunkGenerator;

/** Deterministic, fail-closed world coverage verdict for the FEATURES handoff. */
public final class FeaturesCoverage263 {
    private FeaturesCoverage263() {
    }

    /** Returns a world-level decline before any export work is attempted. */
    public static String preflightReason(ChunkGenerator generator, ServerLevel level) {
        if (level == null || !Level.OVERWORLD.equals(level.dimension())) return "NOT_OVERWORLD";
        if (!(generator instanceof NoiseBasedChunkGenerator)) return "GENERATOR_NOT_NOISE_BASED";
        return null;
    }

    /** Immutable verdict; a null reason means the supplied exec set covers the baked closure. */
    public static final class Verdict {
        public final boolean supported;
        public final List<String> reasons;

        private Verdict(List<String> reasons) {
            this.reasons = Collections.unmodifiableList(new ArrayList<>(reasons));
            this.supported = reasons.isEmpty();
        }

        public String reason() {
            return supported ? null : String.join(",", reasons);
        }

        @Override
        public String toString() {
            return supported ? "OK" : reason();
        }
    }

    /**
     * Assesses one live level using the exporter's discovered closure and the exec-support list
     * supplied by the caller. Names in the forced set preserve the HotSpot oracle override.
     */
    public static Verdict assess(ChunkGenerator generator, ServerLevel level,
            WorldgenFeatureExport263.BakeResult baked, Set<String> execSupported, Set<String> forcedUnsupported) {
        String preflight = preflightReason(generator, level);
        if (preflight != null) return new Verdict(List.of(preflight));
        TreeSet<String> reasons = new TreeSet<>();
        if (baked == null) {
            reasons.add("UNKNOWN_TYPE:unclassified:feature-closure");
            return new Verdict(new ArrayList<>(reasons));
        }
        if (baked.stateCount > 65_535) {
            reasons.add("STATE_COUNT_OVER_65535");
        }
        if (baked.placedCount + baked.configuredCount != 0 && baked.closureTypes.isEmpty()) {
            reasons.add("UNKNOWN_TYPE:unclassified:missing-type-discriminators");
        }
        for (WorldgenFeatureExport263.TypeName type : baked.closureTypes) {
            String kind = kindName(type.kind);
            String qualified = kind + ":" + type.name;
            // "*" (oracle runs with a skip list): every type is covered, the skipped features run nowhere
            boolean all = execSupported != null && execSupported.contains("*");
            if (kind.equals("unclassified") || execSupported == null || (!all && !execSupported.contains(qualified))) {
                reasons.add("UNKNOWN_TYPE:" + kind + ":" + type.name);
            }
            if (matchesAlias(forcedUnsupported, qualified, type.name, kind)) {
                reasons.add("UNKNOWN_TYPE:" + kind + ":" + type.name);
            }
        }
        for (String type : baked.misclassifiedTypes) {
            reasons.add("UNKNOWN_TYPE:unclassified:" + type);
        }
        for (String reference : baked.unresolvedReferences) {
            reasons.add("UNRESOLVED_REF:" + reference);
        }
        for (String tag : baked.unboundTags) {
            reasons.add("UNBOUND_TAG:" + tag);
        }
        if (!baked.sequenceMatches) {
            reasons.add("SEQUENCE_MISMATCH");
        }
        return new Verdict(new ArrayList<>(reasons));
    }

    private static String kindName(int kind) {
        switch (kind) {
            case 0: return "feature";
            case 1: return "placement";
            case 2: return "predicate";
            case 3: return "provider";
            case 4: return "placer";
            case 5: return "decorator";
            case 6: return "size";
            case 7: return "behavior";
            case 8: return "rule_test";
            default: return "unclassified";
        }
    }

    private static boolean matchesAlias(Set<String> values, String qualified, String name, String kind) {
        return values != null && hasAlias(values, qualified, name, kind);
    }

    private static boolean hasAlias(Set<String> values, String qualified, String name, String kind) {
        String simple = simpleName(name);
        String legacy = legacyClassName(simple, kind);
        for (String candidate : values) {
            if (candidate.equalsIgnoreCase(qualified) || candidate.equalsIgnoreCase(name)
                    || candidate.equalsIgnoreCase(simple) || candidate.equalsIgnoreCase(legacy)) {
                return true;
            }
        }
        return false;
    }

    private static String legacyClassName(String simple, String kind) {
        StringBuilder name = new StringBuilder();
        boolean upper = true;
        for (int i = 0; i < simple.length(); i++) {
            char c = simple.charAt(i);
            if (c == '_' || c == '-' || c == '.') {
                upper = true;
            } else {
                name.append(upper ? Character.toUpperCase(c) : c);
                upper = false;
            }
        }
        switch (kind) {
            case "feature": return name.append("Feature").toString();
            case "placement": return name.append("PlacementModifier").toString();
            case "predicate": return name.append("BlockPredicate").toString();
            case "rule_test": return name.append("RuleTest").toString();
            default: return name.toString();
        }
    }

    private static String simpleName(String name) {
        int separator = name.lastIndexOf(':');
        return separator < 0 ? name : name.substring(separator + 1);
    }
}
