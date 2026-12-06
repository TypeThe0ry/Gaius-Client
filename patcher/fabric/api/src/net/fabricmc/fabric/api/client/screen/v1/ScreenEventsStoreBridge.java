package net.fabricmc.fabric.api.client.screen.v1;

import net.fabricmc.fabric.api.event.Event;
import net.minecraft.client.gui.screens.Screen;

/** Public door to the per-screen store for the weaver's hook class (same package as the store). */
public final class ScreenEventsStoreBridge {
    private ScreenEventsStoreBridge() {
    }

    public static <T> Event<T> find(Screen screen, String key) {
        return ScreenEvents.find(screen, key);
    }
}
