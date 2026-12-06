package dev.gaius.fabric.api;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.Screen;

public final class Screens {
    private Screens() {
    }

    public static Screen current(Minecraft mc) {
        return mc.screen;
    }
}
