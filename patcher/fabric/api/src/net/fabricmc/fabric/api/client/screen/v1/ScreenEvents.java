package net.fabricmc.fabric.api.client.screen.v1;

import java.util.IdentityHashMap;
import java.util.Map;
import java.util.function.Function;
import net.fabricmc.fabric.api.event.Event;
import net.fabricmc.fabric.api.event.EventFactory;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.Screen;

public final class ScreenEvents {
    private ScreenEvents() {
    }

    public static final Event<BeforeInit> BEFORE_INIT = EventFactory.createArrayBacked(BeforeInit.class,
        hs -> (mc, scr, w, h) -> each(hs.length, i -> hs[i].beforeInit(mc, scr, w, h)));

    public static final Event<AfterInit> AFTER_INIT = EventFactory.createArrayBacked(AfterInit.class,
        hs -> (mc, scr, w, h) -> each(hs.length, i -> hs[i].afterInit(mc, scr, w, h)));

    static void each(int count, java.util.function.IntConsumer step) {
        for (int i = 0; i < count; i++) {
            step.accept(i);
        }
    }

    @FunctionalInterface
    public interface BeforeInit {
        void beforeInit(Minecraft client, Screen screen, int scaledWidth, int scaledHeight);
    }

    @FunctionalInterface
    public interface AfterInit {
        void afterInit(Minecraft client, Screen screen, int scaledWidth, int scaledHeight);
    }

    @FunctionalInterface
    public interface Remove {
        void onRemove(Screen screen);
    }

    public static Event<Remove> remove(Screen screen) {
        return event(screen, "remove", Remove.class, hs -> scr -> each(hs.length, i -> hs[i].onRemove(scr)));
    }

    /** Per-screen events, created on first use and dropped when the screen is removed. */
    static final Map<Screen, Map<String, Event<?>>> STORE = new IdentityHashMap<>();

    @SuppressWarnings("unchecked")
    static <T> Event<T> event(Screen screen, String key, Class<T> type, Function<T[], T> factory) {
        Map<String, Event<?>> m = STORE.computeIfAbsent(screen, s -> new java.util.HashMap<>());
        Event<?> e = m.get(key);
        if (e == null) {
            e = EventFactory.createArrayBacked(type, factory);
            m.put(key, e);
        }
        return (Event<T>) e;
    }

    @SuppressWarnings("unchecked")
    static <T> Event<T> find(Screen screen, String key) {
        Map<String, Event<?>> m = STORE.get(screen);
        return m == null ? null : (Event<T>) m.get(key);
    }

    public static void gaius$remove(Screen screen) {
        Event<Remove> e = find(screen, "remove");
        if (e != null) {
            e.invoker().onRemove(screen);
        }
        STORE.remove(screen);
    }
}
