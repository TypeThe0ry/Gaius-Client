package dev.gaius.browser.kernel.worldgen;

/** Environment-selected diagnostic hooks; a system property alone never enables a mutation. */
public final class FeaturesMutations263 {
    private static final String ACTIVE = select(System.getenv("GAIUS_FEATURES_MUTANT"),
            System.getProperty("gaius.features.mutate"));

    private FeaturesMutations263() {
    }

    private static String select(String environment, String property) {
        if (environment == null || environment.isEmpty()
                || (property != null && !property.equals(environment))) {
            return null;
        }
        return environment;
    }

    public static String active() {
        return ACTIVE;
    }

    public static boolean enabled(String name) {
        return ACTIVE != null && ACTIVE.equals(name);
    }
}
