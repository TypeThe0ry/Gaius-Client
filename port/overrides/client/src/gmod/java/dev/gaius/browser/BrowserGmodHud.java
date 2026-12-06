package dev.gaius.browser;

import net.minecraft.client.Minecraft;
import org.teavm.jso.JSBody;

/** The host receives a fixed tuple of primitives only while a HUD is active. */
public final class BrowserGmodHud {
    private BrowserGmodHud() {}

    public static void frame(Minecraft client) {
        if (!active()) return;
        var player = client.player;
        var level = client.level;
        if (player == null || level == null || client.gui.hud.isHidden()) {
            clear();
            return;
        }
        publish(player.getX(), player.getY(), player.getZ(), level.getGameTime(),
                client.mouseHandler.isMouseGrabbed());
    }

    @JSBody(script = "return typeof globalThis.__gaiusGmodFrame === 'function';")
    private static native boolean active();

    @JSBody(script = "globalThis.__gaiusGmodFrame();")
    private static native void clear();

    @JSBody(params = {"x", "y", "z", "tick", "playing"}, script =
            "globalThis.__gaiusGmodFrame(x, y, z, tick, playing);")
    private static native void publish(double x, double y, double z, double tick, boolean playing);
}
