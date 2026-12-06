package dev.gaius.fabric.api;

import net.minecraft.client.KeyMapping;

/** Implemented on Options by the weaver (the field is final in the game). */
public interface OptionsAccess {
    void gaius$setKeyMappings(KeyMapping[] mappings);
}
