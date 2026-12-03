package dev.gaius.browser.kernel;

import java.util.ArrayList;
import java.util.Arrays;

/**
 * Dependency graph of the FEATURES kernel jobs (WP10 prototype of the design's {@code FeatureFrontier}). A job is one
 * FEATURES status task of a chunk; it reads and writes the 3x3 chunks around it, so two jobs whose chunks are within
 * Chebyshev distance {@link #OVERLAP} touch a common chunk and must run in registration order: the later job may start
 * (prefix, snapshot) only once every earlier overlapping job has been <em>installed</em> (or cancelled). Jobs that do not
 * overlap are independent and may complete in any order; their results commute because each only touches its own 3x3.
 *
 * <p>Plain Java on arrays and ArrayLists (no iterator removal over wrapper collections: ITERTRAP rules), no vanilla
 * symbol, single threaded (the server thread owns it). Node ids count up from 0 in registration order.
 */
public final class FeatureFrontier {
    /** Chebyshev distance up to which two jobs share a chunk of their 3x3 windows. */
    public static final int OVERLAP = 2;

    public static final int WAITING = 0;
    public static final int READY = 1;
    public static final int RUNNING = 2;
    public static final int DONE = 3;
    public static final int CANCELLED = 4;

    private int[] cx = new int[64];
    private int[] cz = new int[64];
    private int[] state = new int[64];
    private int[] remaining = new int[64];
    private ArrayList<ArrayList<Integer>> dependents = new ArrayList<>();
    private int count;
    private int unfinished;
    /** Test hook: ignore the dependency edges (the mutant "snapshot at registration"). */
    private final boolean ignoreDependencies;

    public FeatureFrontier() {
        this(false);
    }

    public FeatureFrontier(boolean ignoreDependencies) {
        this.ignoreDependencies = ignoreDependencies;
    }

    /** Registers the job of chunk (x, z) after every job registered so far; returns its id. */
    public int register(int x, int z) {
        int id = count++;
        if (id == cx.length) {
            int n = id * 2;
            cx = Arrays.copyOf(cx, n);
            cz = Arrays.copyOf(cz, n);
            state = Arrays.copyOf(state, n);
            remaining = Arrays.copyOf(remaining, n);
        }
        cx[id] = x;
        cz[id] = z;
        dependents.add(new ArrayList<>());
        int deps = 0;
        if (!ignoreDependencies) {
            for (int other = 0; other < id; other++) {
                if (state[other] != DONE && state[other] != CANCELLED
                        && Math.abs((long) cx[other] - x) <= OVERLAP
                        && Math.abs((long) cz[other] - z) <= OVERLAP) {
                    dependents.get(other).add(id);
                    deps++;
                }
            }
        }
        remaining[id] = deps;
        unfinished++;
        if (deps == 0) {
            state[id] = READY;
        } else {
            state[id] = WAITING;
        }
        return id;
    }

    public int state(int id) {
        checkId(id);
        return state[id];
    }

    public int chunkX(int id) {
        checkId(id);
        return cx[id];
    }

    public int chunkZ(int id) {
        checkId(id);
        return cz[id];
    }

    /** Number of registered jobs that are not finished (waiting, ready or running). */
    public int unfinished() {
        return unfinished;
    }

    public int registered() {
        return count;
    }

    /** Takes the ready job with the lowest id and marks it RUNNING; -1 when none is ready. */
    public int pollReady() {
        for (int next = 0; next < count; next++) {
            if (state[next] == READY) {
                state[next] = RUNNING;
                return next;
            }
        }
        return -1;
    }

    /** The running job's result is installed: release its dependents. */
    public void installed(int id) {
        checkId(id);
        if (state[id] != RUNNING && state[id] != READY) {
            throw new IllegalStateException("job " + id + " is not running (state " + state[id] + ")");
        }
        finish(id, DONE);
    }

    /** The job is dropped (chunk unloaded, world closed): dependents stop waiting for it. Idempotent for finished jobs. */
    public void cancel(int id) {
        checkId(id);
        if (state[id] == DONE || state[id] == CANCELLED) {
            return;
        }
        finish(id, CANCELLED);
    }

    private void finish(int id, int to) {
        state[id] = to;
        unfinished--;
        ArrayList<Integer> deps = dependents.get(id);
        for (int i = 0; i < deps.size(); i++) {
            int d = deps.get(i);
            if (state[d] == WAITING && --remaining[d] == 0) {
                state[d] = READY;
            }
        }
        deps.clear();
    }

    private void checkId(int id) {
        if (id < 0 || id >= count) throw new IllegalArgumentException("unknown frontier job " + id);
    }
}
