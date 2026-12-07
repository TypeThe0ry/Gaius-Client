// SPDX-FileCopyrightText: 2026 TypeTheory (Gaius original)
// SPDX-License-Identifier: MIT

package dev.gaius.browser;

import net.minecraft.client.Minecraft;
import org.teavm.jso.JSBody;
import org.teavm.jso.JSFunctor;
import org.teavm.jso.JSObject;

/** Reuses the vanilla world selection flow after a browser graphics reset. */
public final class BrowserWorldRecovery {
    private BrowserWorldRecovery() {
    }

    public static void register() {
        if (needsBridge()) {
            install(BrowserWorldRecovery::open);
        }
    }

    private static void open(String levelId, Failure failure) {
        Minecraft minecraft = Minecraft.getInstance();
        // openWorld renders its loading screen synchronously. Queue it on the client loop so
        // it cannot render from a second JSPI activation while the current frame has a pass open.
        minecraft.schedule(() -> {
            if (!recoveryPending()) {
                return;
            }
            try {
                if (minecraft.level != null || !onTitle()) {
                    failure.report("The title screen is no longer active");
                    return;
                }
                if (levelId.isEmpty() || levelId.equals(".") || levelId.equals("..")
                        || levelId.contains("/") || levelId.contains("\\")
                        || !minecraft.getLevelSource().levelExists(levelId)) {
                    failure.report("The requested save is missing");
                    return;
                }
                // Same call as Play Selected World. Vanilla owns confirmation and backups.
                minecraft.createWorldOpenFlows().openWorld(levelId,
                        () -> failure.report("Opening the save failed or was cancelled"));
            } catch (Exception error) {
                failure.report("Opening the save failed: " + error.getMessage());
            }
        });
    }

    @JSFunctor
    private interface OpenWorld extends JSObject {
        void open(String levelId, Failure failure);
    }

    @JSFunctor
    private interface Failure extends JSObject {
        void report(String reason);
    }

    @JSBody(script = "return globalThis.__gaiusAutoRecoverPending === true && !globalThis.__gaiusOpenWorld;")
    private static native boolean needsBridge();

    @JSBody(params = "open", script = "globalThis.__gaiusOpenWorld = open;")
    private static native void install(OpenWorld open);

    @JSBody(script = "return globalThis.__gaiusAutoRecoverPending === true;")
    private static native boolean recoveryPending();

    @JSBody(script = "const screen = globalThis.__gaiusMinecraftState?.screen || ''; return screen === 'TitleScreen' || screen.endsWith('.TitleScreen');")
    private static native boolean onTitle();
}
