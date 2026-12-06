package net.fabricmc.fabric.api.client.keymapping.v1;

import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.Screen;

/** Where a key mapping applies. Contexts are recorded but conflicts between contexts are not evaluated in this subset. */
public interface KeyMappingContext {
    KeyMappingContext IN_GAME = mc -> dev.gaius.fabric.api.Screens.current(mc) == null;
    KeyMappingContext IN_SCREEN = mc -> dev.gaius.fabric.api.Screens.current(mc) != null;
    KeyMappingContext ALL = mc -> true;

    @SafeVarargs
    static KeyMappingContext forScreen(Class<? extends Screen>... screens) {
        return mc -> {
            for (Class<? extends Screen> c : screens) {
                if (c.isInstance(dev.gaius.fabric.api.Screens.current(mc))) {
                    return true;
                }
            }
            return false;
        };
    }

    static KeyMappingContext of(KeyMapping mapping) {
        return ALL;
    }

    static boolean conflicts(KeyMappingContext a, KeyMappingContext b) {
        return a.conflicts(b);
    }

    boolean isActive(Minecraft client);

    default boolean conflicts(KeyMappingContext other) {
        return true;
    }
}
