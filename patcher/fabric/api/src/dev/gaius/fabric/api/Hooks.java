package dev.gaius.fabric.api;

import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.fabricmc.fabric.api.client.screen.v1.ScreenEvents;
import net.fabricmc.fabric.api.client.screen.v1.ScreenMouseEvents;
import net.fabricmc.fabric.api.event.Event;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.client.multiplayer.ClientLevel;

/**
 * Called from the game by call sites the weaver writes only when a mod uses the matching API class. Each hook keeps
 * the original call in place and adds the event around it.
 */
public final class Hooks {
    private Hooks() {
    }

    public static void startClientTick(Minecraft client) {
        ClientTickEvents.START_CLIENT_TICK.invoker().onStartTick(client);
    }

    public static void endClientTick(Minecraft client) {
        ClientTickEvents.END_CLIENT_TICK.invoker().onEndTick(client);
    }

    public static void startWorldTick(ClientLevel level) {
        ClientTickEvents.START_LEVEL_TICK.invoker().onStartTick(level);
    }

    public static void endWorldTick(ClientLevel level) {
        ClientTickEvents.END_LEVEL_TICK.invoker().onEndTick(level);
    }

    public static void screenBeforeInit(Screen screen, int w, int h) {
        ScreenEvents.BEFORE_INIT.invoker().beforeInit(Minecraft.getInstance(), screen, w, h);
    }

    public static void screenAfterInit(Screen screen, int w, int h) {
        ScreenEvents.AFTER_INIT.invoker().afterInit(Minecraft.getInstance(), screen, w, h);
    }

    public static void screenRemoved(Screen screen) {
        ScreenEvents.gaius$remove(screen);
    }

    @SuppressWarnings("unchecked")
    private static <T> T inv(Screen screen, String key) {
        Event<T> e = ScreenEventsAccess.find(screen, key);
        return e == null ? null : e.invoker();
    }

    public static boolean mouseClicked(Screen screen, MouseButtonEvent event, boolean doubleClick) {
        ScreenMouseEvents.AllowMouseClick allow = inv(screen, "allowMouseClick");
        if (allow != null && !allow.allowMouseClick(screen, event)) {
            return true;
        }
        ScreenMouseEvents.BeforeMouseClick before = inv(screen, "beforeMouseClick");
        if (before != null) {
            before.beforeMouseClick(screen, event);
        }
        boolean r = screen.mouseClicked(event, doubleClick);
        ScreenMouseEvents.AfterMouseClick after = inv(screen, "afterMouseClick");
        return after == null ? r : after.afterMouseClick(screen, event, r);
    }

    public static boolean mouseReleased(Screen screen, MouseButtonEvent event) {
        ScreenMouseEvents.AllowMouseRelease allow = inv(screen, "allowMouseRelease");
        if (allow != null && !allow.allowMouseRelease(screen, event)) {
            return true;
        }
        ScreenMouseEvents.BeforeMouseRelease before = inv(screen, "beforeMouseRelease");
        if (before != null) {
            before.beforeMouseRelease(screen, event);
        }
        boolean r = screen.mouseReleased(event);
        ScreenMouseEvents.AfterMouseRelease after = inv(screen, "afterMouseRelease");
        return after == null ? r : after.afterMouseRelease(screen, event, r);
    }

    public static boolean mouseDragged(Screen screen, MouseButtonEvent event, double dx, double dy) {
        ScreenMouseEvents.AllowMouseDrag allow = inv(screen, "allowMouseDrag");
        if (allow != null && !allow.allowMouseDrag(screen, event, dx, dy)) {
            return true;
        }
        ScreenMouseEvents.BeforeMouseDrag before = inv(screen, "beforeMouseDrag");
        if (before != null) {
            before.beforeMouseDrag(screen, event, dx, dy);
        }
        boolean r = screen.mouseDragged(event, dx, dy);
        ScreenMouseEvents.AfterMouseDrag after = inv(screen, "afterMouseDrag");
        return after == null ? r : after.afterMouseDrag(screen, event, dx, dy, r);
    }

    public static boolean mouseScrolled(Screen screen, double x, double y, double h, double v) {
        ScreenMouseEvents.AllowMouseScroll allow = inv(screen, "allowMouseScroll");
        if (allow != null && !allow.allowMouseScroll(screen, x, y, h, v)) {
            return true;
        }
        ScreenMouseEvents.BeforeMouseScroll before = inv(screen, "beforeMouseScroll");
        if (before != null) {
            before.beforeMouseScroll(screen, x, y, h, v);
        }
        boolean r = screen.mouseScrolled(x, y, h, v);
        ScreenMouseEvents.AfterMouseScroll after = inv(screen, "afterMouseScroll");
        return after == null ? r : after.afterMouseScroll(screen, x, y, h, v, r);
    }
}
