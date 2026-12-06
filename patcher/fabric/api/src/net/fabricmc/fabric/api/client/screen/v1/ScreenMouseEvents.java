package net.fabricmc.fabric.api.client.screen.v1;

import net.fabricmc.fabric.api.event.Event;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.MouseButtonEvent;

/** Per-screen mouse events with the signatures of Fabric API for 26.3. */
public final class ScreenMouseEvents {
    private ScreenMouseEvents() {
    }

    public static Event<AllowMouseClick> allowMouseClick(Screen screen) {
        return ScreenEvents.event(screen, "allowMouseClick", AllowMouseClick.class, cb -> (s, e) -> {
            for (AllowMouseClick c : cb) {
                if (!c.allowMouseClick(s, e)) {
                    return false;
                }
            }
            return true;
        });
    }

    public static Event<BeforeMouseClick> beforeMouseClick(Screen screen) {
        return ScreenEvents.event(screen, "beforeMouseClick", BeforeMouseClick.class, cb -> (s, e) -> {
            for (BeforeMouseClick c : cb) {
                c.beforeMouseClick(s, e);
            }
        });
    }

    public static Event<AfterMouseClick> afterMouseClick(Screen screen) {
        return ScreenEvents.event(screen, "afterMouseClick", AfterMouseClick.class, cb -> (s, e, consumed) -> {
            boolean r = consumed;
            for (AfterMouseClick c : cb) {
                r = c.afterMouseClick(s, e, r);
            }
            return r;
        });
    }

    public static Event<AllowMouseRelease> allowMouseRelease(Screen screen) {
        return ScreenEvents.event(screen, "allowMouseRelease", AllowMouseRelease.class, cb -> (s, e) -> {
            for (AllowMouseRelease c : cb) {
                if (!c.allowMouseRelease(s, e)) {
                    return false;
                }
            }
            return true;
        });
    }

    public static Event<BeforeMouseRelease> beforeMouseRelease(Screen screen) {
        return ScreenEvents.event(screen, "beforeMouseRelease", BeforeMouseRelease.class, cb -> (s, e) -> {
            for (BeforeMouseRelease c : cb) {
                c.beforeMouseRelease(s, e);
            }
        });
    }

    public static Event<AfterMouseRelease> afterMouseRelease(Screen screen) {
        return ScreenEvents.event(screen, "afterMouseRelease", AfterMouseRelease.class, cb -> (s, e, consumed) -> {
            boolean r = consumed;
            for (AfterMouseRelease c : cb) {
                r = c.afterMouseRelease(s, e, r);
            }
            return r;
        });
    }

    public static Event<AllowMouseDrag> allowMouseDrag(Screen screen) {
        return ScreenEvents.event(screen, "allowMouseDrag", AllowMouseDrag.class, cb -> (s, e, dx, dy) -> {
            for (AllowMouseDrag c : cb) {
                if (!c.allowMouseDrag(s, e, dx, dy)) {
                    return false;
                }
            }
            return true;
        });
    }

    public static Event<BeforeMouseDrag> beforeMouseDrag(Screen screen) {
        return ScreenEvents.event(screen, "beforeMouseDrag", BeforeMouseDrag.class, cb -> (s, e, dx, dy) -> {
            for (BeforeMouseDrag c : cb) {
                c.beforeMouseDrag(s, e, dx, dy);
            }
        });
    }

    public static Event<AfterMouseDrag> afterMouseDrag(Screen screen) {
        return ScreenEvents.event(screen, "afterMouseDrag", AfterMouseDrag.class, cb -> (s, e, dx, dy, consumed) -> {
            boolean r = consumed;
            for (AfterMouseDrag c : cb) {
                r = c.afterMouseDrag(s, e, dx, dy, r);
            }
            return r;
        });
    }

    public static Event<AllowMouseScroll> allowMouseScroll(Screen screen) {
        return ScreenEvents.event(screen, "allowMouseScroll", AllowMouseScroll.class, cb -> (s, x, y, h, v) -> {
            for (AllowMouseScroll c : cb) {
                if (!c.allowMouseScroll(s, x, y, h, v)) {
                    return false;
                }
            }
            return true;
        });
    }

    public static Event<BeforeMouseScroll> beforeMouseScroll(Screen screen) {
        return ScreenEvents.event(screen, "beforeMouseScroll", BeforeMouseScroll.class, cb -> (s, x, y, h, v) -> {
            for (BeforeMouseScroll c : cb) {
                c.beforeMouseScroll(s, x, y, h, v);
            }
        });
    }

    public static Event<AfterMouseScroll> afterMouseScroll(Screen screen) {
        return ScreenEvents.event(screen, "afterMouseScroll", AfterMouseScroll.class, cb -> (s, x, y, h, v, consumed) -> {
            boolean r = consumed;
            for (AfterMouseScroll c : cb) {
                r = c.afterMouseScroll(s, x, y, h, v, r);
            }
            return r;
        });
    }

    @FunctionalInterface
    public interface AllowMouseClick {
        boolean allowMouseClick(Screen screen, MouseButtonEvent event);
    }

    @FunctionalInterface
    public interface BeforeMouseClick {
        void beforeMouseClick(Screen screen, MouseButtonEvent event);
    }

    @FunctionalInterface
    public interface AfterMouseClick {
        boolean afterMouseClick(Screen screen, MouseButtonEvent event, boolean consumed);
    }

    @FunctionalInterface
    public interface AllowMouseRelease {
        boolean allowMouseRelease(Screen screen, MouseButtonEvent event);
    }

    @FunctionalInterface
    public interface BeforeMouseRelease {
        void beforeMouseRelease(Screen screen, MouseButtonEvent event);
    }

    @FunctionalInterface
    public interface AfterMouseRelease {
        boolean afterMouseRelease(Screen screen, MouseButtonEvent event, boolean consumed);
    }

    @FunctionalInterface
    public interface AllowMouseDrag {
        boolean allowMouseDrag(Screen screen, MouseButtonEvent event, double horizontalAmount, double verticalAmount);
    }

    @FunctionalInterface
    public interface BeforeMouseDrag {
        void beforeMouseDrag(Screen screen, MouseButtonEvent event, double horizontalAmount, double verticalAmount);
    }

    @FunctionalInterface
    public interface AfterMouseDrag {
        boolean afterMouseDrag(Screen screen, MouseButtonEvent event, double horizontalAmount, double verticalAmount, boolean consumed);
    }

    @FunctionalInterface
    public interface AllowMouseScroll {
        boolean allowMouseScroll(Screen screen, double mouseX, double mouseY, double horizontalAmount, double verticalAmount);
    }

    @FunctionalInterface
    public interface BeforeMouseScroll {
        void beforeMouseScroll(Screen screen, double mouseX, double mouseY, double horizontalAmount, double verticalAmount);
    }

    @FunctionalInterface
    public interface AfterMouseScroll {
        boolean afterMouseScroll(Screen screen, double mouseX, double mouseY, double horizontalAmount, double verticalAmount, boolean consumed);
    }
}
