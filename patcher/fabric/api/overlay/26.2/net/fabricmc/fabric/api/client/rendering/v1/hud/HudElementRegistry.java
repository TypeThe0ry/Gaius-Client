package net.fabricmc.fabric.api.client.rendering.v1.hud;

import java.util.ArrayList;
import java.util.List;
import java.util.function.Function;
import net.minecraft.client.DeltaTracker;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.resources.Identifier;

/**
 * Registered HUD elements. In this subset they are drawn in order after the vanilla HUD of the frame; ordering against
 * vanilla layers is not modelled: "before" and "after" a vanilla id both mean after the vanilla HUD.
 */
public interface HudElementRegistry {
    List<Entry> ENTRIES = new ArrayList<>();

    final class Entry {
        final Identifier id;
        HudElement element;

        Entry(Identifier id, HudElement element) {
            this.id = id;
            this.element = element;
        }
    }

    private static int indexOf(Identifier id) {
        for (int i = 0; i < ENTRIES.size(); i++) {
            if (ENTRIES.get(i).id.equals(id)) {
                return i;
            }
        }
        return -1;
    }

    static void addFirst(Identifier id, HudElement element) {
        ENTRIES.add(0, new Entry(id, element));
    }

    static void addLast(Identifier id, HudElement element) {
        ENTRIES.add(new Entry(id, element));
    }

    static void attachElementBefore(Identifier beforeThis, Identifier id, HudElement element) {
        int i = indexOf(beforeThis);
        ENTRIES.add(i < 0 ? ENTRIES.size() : i, new Entry(id, element));
    }

    static void attachElementAfter(Identifier afterThis, Identifier id, HudElement element) {
        int i = indexOf(afterThis);
        ENTRIES.add(i < 0 ? ENTRIES.size() : i + 1, new Entry(id, element));
    }

    static void removeElement(Identifier id) {
        int i = indexOf(id);
        if (i >= 0) {
            ENTRIES.remove(i);
        }
    }

    static void replaceElement(Identifier id, Function<HudElement, HudElement> replacer) {
        int i = indexOf(id);
        if (i >= 0) {
            ENTRIES.get(i).element = replacer.apply(ENTRIES.get(i).element);
        } else {
            ENTRIES.add(new Entry(id, replacer.apply((g, t) -> { })));
        }
    }

    static void gaius$render(GuiGraphicsExtractor graphics, DeltaTracker tracker) {
        for (int i = 0; i < ENTRIES.size(); i++) {
            ENTRIES.get(i).element.extractRenderState(graphics, tracker);
        }
    }
}
