package dev.gaius.browser;

import it.unimi.dsi.fastutil.longs.LongOpenHashSet;
import org.teavm.jso.JSBody;

/** Separate, optional permits for distant tickets. A permit never replaces or expires a ticket. */
public final class BrowserPlayerTicketFrontier {
    // Chebyshev player-ticket priority. Keep the simulation-distance-6 area and its dependency halo
    // on the existing admission path. This is not a change to any chunk-status radius.
    private static final int PROTECTED_PRIORITY = 8;
    private final LongOpenHashSet extra = new LongOpenHashSet();

    public int baseInExecution(int inExecution) {
        return inExecution - extra.size();
    }

    public boolean canAdmitExtra(int priority, int baseLimit) {
        return priority > PROTECTED_PRIORITY && extra.size() < configuredSlots() - baseLimit;
    }

    public void admitExtra(long pos, int inExecution) {
        extra.add(pos);
        publish(inExecution + 1, extra.size());
    }

    public void release(long pos) {
        extra.remove(pos);
    }

    /**
     * Extra-admission slots, default 20 (4 base + 16 distant). Page parameter gaiusFrontier=0 disables, 5..32 overrides.
     * Read each time so queuing before the diagnostic message can't cache a disabled value.
     */
    @JSBody(script = "const v = globalThis.__gaiusFrontierSlots; return v === undefined ? 20 : v | 0;")
    public static native int configuredSlots();

    @JSBody(params = {"inExecution", "extra"}, script = """
            if (globalThis.__gaiusServerTickTelemetryEnabled !== true) return;
            const stats = globalThis.__gaiusServerTickTelemetry || (globalThis.__gaiusServerTickTelemetry = {});
            const frontier = stats.frontier || (stats.frontier = {slots: globalThis.__gaiusFrontierSlots === undefined ? 20 : globalThis.__gaiusFrontierSlots,
              extraAdmissions: 0, peakExtra: 0, peakInExecution: 0});
            frontier.extraAdmissions++;
            frontier.peakExtra = Math.max(frontier.peakExtra, extra);
            frontier.peakInExecution = Math.max(frontier.peakInExecution, inExecution);
            """)
    private static native void publish(int inExecution, int extra);
}
