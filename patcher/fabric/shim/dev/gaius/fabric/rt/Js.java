package dev.gaius.fabric.rt;

/** Page bridge. The weaver adds the TeaVM @JSBody annotation to publish() in the shipped class. */
public final class Js {
    private Js() {
    }

    public static native void publish(String json);
}
