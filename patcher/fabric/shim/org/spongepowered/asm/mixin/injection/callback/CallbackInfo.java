package org.spongepowered.asm.mixin.injection.callback;

/** API-compatible subset of the Mixin callback object, provided by the Gaius Fabric weaver. */
public class CallbackInfo {
    private static final int CAN_CANCEL = 1;
    private static final int DID_CANCEL = 2;

    private final String label;
    private int flags;

    public CallbackInfo(String name, boolean cancellable) {
        label = name;
        flags = cancellable ? CAN_CANCEL : 0;
    }

    public String getId() {
        return label;
    }

    public boolean isCancellable() {
        return (flags & CAN_CANCEL) != 0;
    }

    public boolean isCancelled() {
        return (flags & DID_CANCEL) != 0;
    }

    public void cancel() {
        if (!isCancellable()) {
            throw new IllegalStateException("Callback '" + label + "' was declared non-cancellable");
        }
        flags |= DID_CANCEL;
    }
}
