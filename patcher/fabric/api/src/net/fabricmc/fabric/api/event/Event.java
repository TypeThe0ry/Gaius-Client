package net.fabricmc.fabric.api.event;

import net.minecraft.resources.Identifier;

/** API-compatible subset of Fabric's event: one invoker, listeners registered in order. Phases are accepted but not ordered. */
public abstract class Event<T> {
    protected volatile T invoker;

    public final T invoker() {
        return invoker;
    }

    public abstract void register(T listener);

    public void register(Identifier phase, T listener) {
        register(listener);
    }

    public void addPhaseOrdering(Identifier firstPhase, Identifier secondPhase) {
    }
}
