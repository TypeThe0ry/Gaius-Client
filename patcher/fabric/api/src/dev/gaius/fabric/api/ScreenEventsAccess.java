package dev.gaius.fabric.api;

import net.fabricmc.fabric.api.event.Event;
import net.minecraft.client.gui.screens.Screen;

/** Reaches the package-private per-screen store without changing the public API classes. */
final class ScreenEventsAccess {
    private ScreenEventsAccess() {
    }

    static <T> Event<T> find(Screen screen, String key) {
        return net.fabricmc.fabric.api.client.screen.v1.ScreenEventsStoreBridge.find(screen, key);
    }
}
