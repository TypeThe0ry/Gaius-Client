package dev.gaius.fabric.api;

import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.Options;

/** Adds a mod's key mapping to the options table so the controls screen shows it and options.txt keeps its key. */
public final class Keys {
    private Keys() {
    }

    public static KeyMapping register(KeyMapping mapping) {
        Options options = Minecraft.getInstance().options;
        for (KeyMapping k : options.keyMappings) {
            if (k == mapping) {
                return mapping;
            }
            if (k.getName().equals(mapping.getName())) {
                throw new IllegalArgumentException("Attempted to register a key binding twice: " + mapping.getName());
            }
        }
        KeyMapping[] next = new KeyMapping[options.keyMappings.length + 1];
        System.arraycopy(options.keyMappings, 0, next, 0, options.keyMappings.length);
        next[next.length - 1] = mapping;
        ((OptionsAccess) (Object) options).gaius$setKeyMappings(next);
        options.load();
        return mapping;
    }
}
