package net.fabricmc.fabric.api.client.event.lifecycle.v1;

import net.fabricmc.fabric.api.event.Event;
import net.fabricmc.fabric.api.event.EventFactory;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;

public final class ClientTickEvents {
    private ClientTickEvents() {
    }

    public static final Event<StartTick> START_CLIENT_TICK = EventFactory.createArrayBacked(StartTick.class,
        hs -> mc -> fan(hs.length, i -> hs[i].onStartTick(mc)));

    public static final Event<EndTick> END_CLIENT_TICK = EventFactory.createArrayBacked(EndTick.class,
        hs -> mc -> fan(hs.length, i -> hs[i].onEndTick(mc)));

    public static final Event<StartLevelTick> START_LEVEL_TICK = EventFactory.createArrayBacked(StartLevelTick.class,
        hs -> level -> fan(hs.length, i -> hs[i].onStartTick(level)));

    public static final Event<EndLevelTick> END_LEVEL_TICK = EventFactory.createArrayBacked(EndLevelTick.class,
        hs -> level -> fan(hs.length, i -> hs[i].onEndTick(level)));

    /** Runs the step for every registered handler index in registration order. */
    private static void fan(int count, java.util.function.IntConsumer step) {
        for (int i = 0; i < count; i++) {
            step.accept(i);
        }
    }

    @FunctionalInterface
    public interface StartTick {
        void onStartTick(Minecraft client);
    }

    @FunctionalInterface
    public interface EndTick {
        void onEndTick(Minecraft client);
    }

    @FunctionalInterface
    public interface StartLevelTick {
        void onStartTick(ClientLevel world);
    }

    @FunctionalInterface
    public interface EndLevelTick {
        void onEndTick(ClientLevel world);
    }
}
