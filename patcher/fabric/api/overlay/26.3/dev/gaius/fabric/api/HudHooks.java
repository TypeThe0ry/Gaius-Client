package dev.gaius.fabric.api;

import net.minecraft.client.DeltaTracker;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.Hud;

public final class HudHooks {
    private HudHooks() {
    }

    /** Called at the end of Hud.extractRenderState: registered HUD elements draw after the vanilla HUD. */
    public static void hudRender(Hud hud, GuiGraphicsExtractor graphics, DeltaTracker tracker) {
        net.fabricmc.fabric.api.client.rendering.v1.hud.HudElementRegistry.gaius$render(graphics, tracker);
    }
}
