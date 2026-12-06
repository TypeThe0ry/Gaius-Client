package net.fabricmc.loader.api;

import net.fabricmc.api.EnvType;

/** Small subset of the loader API: what a client mod needs to find out about the running mod set. */
public final class FabricLoader {
    private static final FabricLoader INSTANCE = new FabricLoader();

    private FabricLoader() {
    }

    public static FabricLoader getInstance() {
        return INSTANCE;
    }

    public boolean isModLoaded(String id) {
        return dev.gaius.fabric.rt.Rt.isModLoaded(id);
    }

    public EnvType getEnvironmentType() {
        return EnvType.CLIENT;
    }

    public boolean isDevelopmentEnvironment() {
        return false;
    }
}
