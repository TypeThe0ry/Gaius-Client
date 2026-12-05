package dev.gaius.browser;

import java.util.Queue;
import net.minecraft.world.phys.Vec3;
import org.teavm.jso.JSBody;

/**
 * Time-sliced driver for SectionOcclusionGraph's full rebuild (the vanilla lambda that
 * {@code scheduleFullUpdate} hands to {@code Util.backgroundExecutor()}). The browser client runs
 * that lambda synchronously, so on a large view distance one camera-cell change stalls a frame for
 * the whole breadth-first walk. The patched {@code runUpdates} loop head asks {@link #shouldYield}
 * and returns with the walk queue intact; the lambda parks its state here and the next
 * {@code update()} resumes it before {@code runPartialUpdate}. The walk, its inputs (the cloned
 * loaded/empty sets) and the publication step are untouched, so the finished graph is the one
 * vanilla would publish; only the publication moment moves, like a slow background thread.
 *
 * <p>A walk that fits in one slice (MIN_SLICE_MS, about half a 60 fps frame) finishes inside the
 * frame that started it, exactly like the unpatched client. Runtime switch: {@code gaiusOccSlice=0}.
 */
public final class BrowserOccGraphIncremental {
    private static final boolean ENABLED = enabled();
    private static final double ONE_SHOT_MS = param("gaiusOccOneShotMs", 20.0);
    private static final double MIN_SLICE_MS = param("gaiusOccSliceMs", 8.0);
    private static final double MAX_SLICE_MS = param("gaiusOccSliceMaxMs", 14.0);
    private static final double TARGET_FRAMES = param("gaiusOccFrames", 24.0);
    private static final double DUTY_WAIT = param("gaiusOccDuty", 1.0);
    private static final boolean ADAPTIVE = param("gaiusOccAdaptive", 1.0) != 0.0;
    private static final double ADAPT_MIN_MS = param("gaiusOccAdaptMinMs", 4.0);
    private static final double ADAPT_FRAME_MS = param("gaiusOccFrameMs", 16.7);
    private static final int CHECK_MASK = 31;
    private static double lastFrameStart;
    private static double lastFrameMs;
    private static double sliceMsThisFrame;
    private static double sliceMsPrevFrame;
    private static double lastEnd;

    private static Runnable job;
    private static boolean pending;
    private static Object pendingState;
    private static Object pendingQueue;
    private static Object heldCenter;
    private static Vec3 heldPos;
    private static boolean heldSmart;
    private static int restarts;
    private static boolean active;
    private static Queue<?> activeQueue;
    private static double deadline;
    private static int counter;
    private static boolean ranThisUpdate;
    private static double previousJobMs;
    private static double jobMs;
    private static int jobSlices;
    private static double sliceStart;
    private static int jobs;
    private static int slicedJobs;
    private static int slices;
    private static double maxJobMs;
    private static double maxSliceMs;
    private static int maxJobSlices;

    private BrowserOccGraphIncremental() {
    }

    /** Called at the head of SectionOcclusionGraph.update. */
    public static void frameStart() {
        ranThisUpdate = false;
        double t = now();
        lastFrameMs = lastFrameStart == 0.0 ? 0.0 : t - lastFrameStart;
        lastFrameStart = t;
        sliceMsPrevFrame = sliceMsThisFrame;
        sliceMsThisFrame = 0.0;
    }

    /** scheduleFullUpdate must wait while a sliced job is parked (vanilla waits for the old Future). */
    public static boolean busy() {
        if (pending) {
            return true;
        }
        // Chunk arrival invalidates the graph many times a second while loading; every graph built
        // for such a batch is stale on completion. Leave at least one job's duration between
        // starts (at most half the main thread) so rebuilds cannot crowd out the rest of the frame.
        return ENABLED && previousJobMs > MIN_SLICE_MS && now() - lastEnd < previousJobMs * DUTY_WAIT;
    }

    /** The vanilla lambda, kept so a parked job can be resumed through its own captured inputs. */
    public static void remember(Runnable lambda) {
        job = lambda;
    }

    /** Resume a parked job once per update, just before runPartialUpdate reads the current graph. */
    public static void pump() {
        if (pending && !ranThisUpdate && job != null) {
            job.run();
        }
    }

    /**
     * 0 = start a fresh walk, 1 = resume the parked walk, 2 = the ViewArea re-centred while the walk
     * was parked (its slots now describe other positions), so the walk is dropped and restarted.
     */
    public static int mode(Object center) {
        if (!pending) {
            return 0;
        }
        if (!center.equals(heldCenter)) {
            cancel();
            restarts++;
            return 2;
        }
        return 1;
    }

    /** The camera position/smart-cull the walk started with, even when resumed on a later frame. */
    public static Vec3 pos(Vec3 current) {
        return heldPos;
    }

    public static boolean smart(boolean current) {
        return heldSmart;
    }

    public static Object state() {
        return pendingState;
    }

    public static Object queue() {
        return pendingQueue;
    }

    /** The vanilla lambda is about to call runUpdates for a fresh or resumed walk. */
    public static void enter(Queue<?> queue, Object center, Vec3 pos, boolean smart) {
        ranThisUpdate = true;
        if (!pending) {
            heldCenter = center;
            heldPos = pos;
            heldSmart = smart;
        }
        if (!ENABLED) {
            return;
        }
        activeQueue = queue;
        active = true;
        counter = 0;
        sliceStart = now();
        if (!pending) {
            jobMs = 0.0;
            jobSlices = 0;
        }
        double budget = previousJobMs / TARGET_FRAMES;
        if (budget < MIN_SLICE_MS) {
            budget = MIN_SLICE_MS;
        } else if (budget > MAX_SLICE_MS) {
            budget = MAX_SLICE_MS;
        }
        if (ADAPTIVE && lastFrameMs > 0.0 && budget < Double.POSITIVE_INFINITY) {
            // What the frame costs without graph slices; give the slice only the headroom under the
            // target frame time, but never less than ADAPT_MIN_MS so the walk keeps advancing.
            double rest = lastFrameMs - sliceMsPrevFrame;
            double room = ADAPT_FRAME_MS - rest;
            if (room < ADAPT_MIN_MS) {
                room = ADAPT_MIN_MS;
            }
            if (room < budget) {
                budget = room;
            }
        }
        deadline = sliceStart + budget;
    }

    /** Loop-head check inside SectionOcclusionGraph.runUpdates. */
    public static boolean shouldYield(Queue<?> queue) {
        if (!active || queue != activeQueue) {
            return false;
        }
        if ((++counter & CHECK_MASK) != 0) {
            return false;
        }
        return now() >= deadline;
    }

    /**
     * runUpdates returned. If the walk finished the lambda publishes the graph (returns true);
     * otherwise park the state for the next update.
     */
    public static boolean leave(Queue<?> queue, Object state) {
        if (!ENABLED) {
            return true;
        }
        active = false;
        activeQueue = null;
        double ms = now() - sliceStart;
        sliceMsThisFrame += ms;
        jobMs += ms;
        jobSlices++;
        slices++;
        if (ms > maxSliceMs) {
            maxSliceMs = ms;
        }
        if (queue.isEmpty()) {
            boolean wasSliced = pending;
            pending = false;
            pendingState = null;
            pendingQueue = null;
            previousJobMs = jobMs;
            lastEnd = now();
            jobs++;
            if (jobSlices > 1) {
                slicedJobs++;
            }
            if (jobMs > maxJobMs) {
                maxJobMs = jobMs;
            }
            if (jobSlices > maxJobSlices) {
                maxJobSlices = jobSlices;
            }
            if (wasSliced || jobMs > ONE_SHOT_MS) {
                log(now(), jobMs, jobSlices, jobs, slicedJobs, slices, maxJobMs, maxSliceMs, maxJobSlices, restarts);
            }
            return true;
        }
        pending = true;
        pendingState = state;
        pendingQueue = queue;
        return false;
    }

    /** waitAndReset replaces the ViewArea; a parked walk over the old one is dropped. */
    public static boolean cancel() {
        boolean was = pending;
        previousJobMs = 0.0;
        pending = false;
        pendingState = null;
        pendingQueue = null;
        active = false;
        activeQueue = null;
        return was;
    }

    @JSBody(script = "return performance.now();")
    private static native double now();

    @JSBody(script = """
            try {
              const value = new URLSearchParams(String(location.search || '')).get('gaiusOccSlice');
              return !(value === '0' || value === 'false');
            } catch (ignored) {
              return true;
            }
            """)
    private static native boolean enabled();

    @JSBody(params = {"name", "fallback"}, script = """
            try {
              const raw = new URLSearchParams(String(location.search || '')).get(name);
              if (raw === null || raw === '') return fallback;
              const value = Number(raw);
              return Number.isFinite(value) && value >= 0 ? value : fallback;
            } catch (ignored) {
              return fallback;
            }
            """)
    private static native double param(String name, double fallback);

    @JSBody(params = {"t", "ms", "n", "jobs", "sliced", "slices", "maxJob", "maxSlice", "maxN", "restarts"},
            script = "const L=globalThis.__occLog||(globalThis.__occLog=[]);"
                    + "if(L.length<200000)L.push([3,t,ms,n,jobs,sliced,slices,maxJob,maxSlice,maxN,restarts]);")
    private static native void log(double t, double ms, double n, double jobs, double sliced, double slices,
            double maxJob, double maxSlice, double maxN, double restarts);
}
