package net.fabricmc.fabric.api.client.keymapping.v1;

import com.mojang.blaze3d.platform.InputConstants;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;

public final class KeyMappingHelper {
    private KeyMappingHelper() {
    }

    public static KeyMapping registerKeyMapping(KeyMapping keyMapping) {
        java.util.Objects.requireNonNull(keyMapping, "key mapping cannot be null");
        return dev.gaius.fabric.api.Keys.register(keyMapping);
    }

    public static KeyMapping registerKeyMapping(KeyMapping keyMapping, KeyMappingContext context) {
        return registerKeyMapping(keyMapping);
    }

    public static boolean isActiveAndMatches(KeyMapping mapping, KeyEvent event) {
        return mapping.matches(event);
    }

    public static boolean isActiveAndMatches(KeyMapping mapping, MouseButtonEvent event) {
        return mapping.matchesMouse(event);
    }

    public static InputConstants.Key getBoundKeyOf(KeyMapping mapping) {
        return InputConstants.getKey(mapping.saveString());
    }
}
