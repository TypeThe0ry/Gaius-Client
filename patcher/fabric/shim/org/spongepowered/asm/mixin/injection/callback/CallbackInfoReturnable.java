package org.spongepowered.asm.mixin.injection.callback;

/** API-compatible subset of the Mixin return-value callback object. */
public class CallbackInfoReturnable<R> extends CallbackInfo {
    private R returnValue;

    public CallbackInfoReturnable(String name, boolean cancellable) {
        super(name, cancellable);
    }

    public CallbackInfoReturnable(String name, boolean cancellable, R returnValue) {
        super(name, cancellable);
        this.returnValue = returnValue;
    }

    public R getReturnValue() {
        return returnValue;
    }

    public void setReturnValue(R value) {
        cancel();
        returnValue = value;
    }

    /** Used by generated code: reads the value without forcing cancellation semantics. */
    public R gaius$value() {
        return returnValue;
    }

    public void gaius$set(R value) {
        returnValue = value;
    }
}
