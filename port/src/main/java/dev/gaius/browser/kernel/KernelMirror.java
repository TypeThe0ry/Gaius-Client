package dev.gaius.browser.kernel;

import dev.gaius.browser.JsBatch;
import org.teavm.jso.JSBody;

public final class KernelMirror {
    private static int mesherEnabledState;

    private KernelMirror() {
    }

    public static boolean enabled(String kernel) {
        if (JsBatch.enabled() && "mesher".equals(kernel)) {
            int state = mesherEnabledState;
            if (state == 0) {
                state = enabledJs(kernel) ? 1 : -1;
                mesherEnabledState = state;
            }
            return state > 0;
        }
        return enabledJs(kernel);
    }

    @JSBody(params = "kernel", script = "var scope = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var mirror = scope.GaiusKernelMirror;"
            + "return !!mirror && mirror.enabled(kernel) === true;")
    private static native boolean enabledJs(String kernel);
}
