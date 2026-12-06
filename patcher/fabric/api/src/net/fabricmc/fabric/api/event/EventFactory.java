package net.fabricmc.fabric.api.event;

import java.lang.reflect.Array;
import java.util.function.Function;

public final class EventFactory {
    private EventFactory() {
    }

    @SuppressWarnings("unchecked")
    public static <T> Event<T> createArrayBacked(Class<? super T> type, Function<T[], T> invokerFactory) {
        return new ArrayBacked<T>((Class<T>) type, invokerFactory);
    }

    public static <T> Event<T> createArrayBacked(Class<T> type, T emptyInvoker, Function<T[], T> invokerFactory) {
        return new ArrayBacked<T>(type, invokerFactory);
    }

    private static final class ArrayBacked<T> extends Event<T> {
        private final Class<T> type;
        private final Function<T[], T> factory;
        private T[] handlers;

        @SuppressWarnings("unchecked")
        ArrayBacked(Class<T> type, Function<T[], T> factory) {
            this.type = type;
            this.factory = factory;
            this.handlers = (T[]) Array.newInstance(type, 0);
            this.invoker = factory.apply(handlers);
        }

        @Override
        @SuppressWarnings("unchecked")
        public synchronized void register(T listener) {
            T[] next = (T[]) Array.newInstance(type, handlers.length + 1);
            System.arraycopy(handlers, 0, next, 0, handlers.length);
            next[handlers.length] = listener;
            handlers = next;
            invoker = factory.apply(next);
        }
    }
}
