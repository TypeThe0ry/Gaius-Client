package dev.gaius.browser.kernel;

import java.util.ArrayList;
import java.util.concurrent.CompletableFuture;

/**
 * Server-thread FEATURES handoff. Preparation, installation and fallback run in the owner poll
 * or emergency drain. Future continuations run only after the active mutation pass has finished.
 * Transport callbacks publish bytes/error and a volatile flag only.
 * No worker callback mutates the world, wakes the server or completes a generation future.
 *
 * <p>The caller owns prefix progress: prepare runs the prefix and makes a snapshot; fallback must
 * run exactly the remaining vanilla suffix, including the whole operation if preparation failed
 * before its prefix. If prefix progress is not safely resumable, prepare must throw
 * {@link FatalException}; installation may decline with {@link DiffRejectedException} only before
 * any mutation. All other installation failures terminate exceptionally without a vanilla retry.
 * Callbacks transfer ownership of their byte array and must not modify it after publication.
 * All methods except {@link Callback#complete(byte[], String)} belong to the server thread.
 * This class installs no production status hook.
 */
public final class FeaturesJobFrontier<T> {
    public static final int MAX_IN_FLIGHT = 8;
    private static final java.util.concurrent.atomic.AtomicLong REENTRANT_COUNT =
            new java.util.concurrent.atomic.AtomicLong();

    public static long reentrantCount() {
        return REENTRANT_COUNT.get();
    }

    /** A non-resumable failure, possibly after mutation; never run fallback for this job. */
    public static final class FatalException extends Exception {
        private static final long serialVersionUID = 1L;

        public FatalException(String message, Throwable cause) {
            super(message, cause);
        }
    }

    /** A validated, mutation-free diff rejection for which the vanilla suffix remains safe. */
    public static final class DiffRejectedException extends Exception {
        private static final long serialVersionUID = 1L;

        public DiffRejectedException(String message, Throwable cause) {
            super(message, cause);
        }
    }

    public interface Callback {
        void complete(byte[] diff, String error);
    }

    public interface Task<T> {
        /** Ordinary exceptions permit fallback; non-resumable prefix progress must be fatal. */
        byte[] prepare() throws Exception;

        /** False or an exception declines submission; callback may also complete synchronously. */
        boolean submit(byte[] snapshot, Callback callback) throws Exception;

        /** Only DiffRejectedException permits fallback; every other failure is terminal. */
        T install(byte[] diff) throws Exception;

        /** Runs after READY, using caller-owned prefix progress; never rerun an executed prefix. */
        T fallback(String reason) throws Exception;
    }

    private final FeatureFrontier frontier = new FeatureFrontier();
    private final ArrayList<Job> jobs = new ArrayList<>();
    private ArrayList<Runnable> completions;
    private int inFlight;
    private boolean closed;
    private boolean polling;

    public final class Ticket {
        private final int id;
        private final CompletableFuture<T> future = new CompletableFuture<>();

        private Ticket(int id) {
            this.id = id;
        }

        public int id() {
            return id;
        }

        public CompletableFuture<T> future() {
            return future;
        }

        public void cancel() {
            Job job = jobs.get(id);
            if (job != null) cancelJob(job);
        }
    }

    private final class Job {
        private Task<T> task;
        private Ticket ticket;
        private final long timeout;
        private long submittedAt;
        private boolean awaiting;
        private byte[] diff;
        private byte[] snapshot;
        private String error;
        private volatile boolean published;
        private boolean terminal;

        private Job(Task<T> task, long timeout, int id) {
            this.task = task;
            this.timeout = timeout;
            ticket = new Ticket(id);
        }

        private synchronized void publish(byte[] bytes, String failure) {
            if (published || terminal) return;
            diff = bytes;
            error = failure;
            published = true;
        }

        private synchronized void terminate() {
            terminal = true;
            task = null;
            ticket = null;
            snapshot = null;
            diff = null;
            error = null;
        }
    }

    /** Timeout uses the same monotonic units as poll's clock; it must be positive. */
    public Ticket register(int chunkX, int chunkZ, long timeout, Task<T> task) {
        if (task == null) throw new IllegalArgumentException("null task");
        if (timeout <= 0) throw new IllegalArgumentException("nonpositive timeout");
        if (closed) throw new IllegalStateException("closed frontier");
        int id = frontier.register(chunkX, chunkZ);
        Job job = new Job(task, timeout, id);
        jobs.add(job);
        return job.ticket;
    }

    public int inFlight() {
        return inFlight;
    }

    public int unfinished() {
        return frontier.unfinished();
    }

    /**
     * Poll regularly even if no callback arrives. Clock is monotonic, with elapsed intervals less
     * than 2^63 units; subtraction supports clock wrap. Timeout and callback races settle once.
     */
    public void poll(long now) {
        if (polling) {
            REENTRANT_COUNT.incrementAndGet();
            throw new IllegalStateException("reentrant poll");
        }
        polling = true;
        try {
            int budget = jobs.size();
            for (int id = 0; id < budget; id++) {
                Job job = jobs.get(id);
                if (job == null || job.terminal) continue;
                if (job.ticket.future.isCancelled()) {
                    cancelJob(job);
                } else if (job.awaiting) {
                    if (job.published) finishPublished(job);
                    else if (now - job.submittedAt >= job.timeout) fallback(job, "timeout");
                }
            }
            for (int n = 0; n < budget && inFlight < MAX_IN_FLIGHT && !closed; n++) {
                int id = frontier.pollReady();
                if (id < 0) break;
                Job job = jobs.get(id);
                if (job.ticket.future.isCancelled()) {
                    cancelJob(job);
                    continue;
                }
                begin(job, now);
            }
        } finally {
            endPass();
        }
    }

    private void begin(Job job, long now) {
        if (!prepare(job)) return;
        job.awaiting = true;
        job.submittedAt = now;
        inFlight++;
        try {
            if (!job.task.submit(job.snapshot, job::publish)) {
                fallback(job, "submission declined");
            } else if (job.published && !job.terminal) {
                finishPublished(job);
            }
        } catch (FatalException error) {
            if (!job.terminal) finish(job, null, error);
        } catch (Exception error) {
            if (!job.terminal) fallback(job, "submission failed");
        } catch (Throwable error) {
            if (!job.terminal) finish(job, null, error);
        } finally {
            job.snapshot = null;
        }
    }

    private boolean prepare(Job job) {
        byte[] snapshot;
        try {
            snapshot = job.task.prepare();
            if (snapshot == null || snapshot.length == 0) {
                fallback(job, "invalid snapshot");
                return false;
            }
        } catch (FatalException error) {
            if (!job.terminal) finish(job, null, error);
            return false;
        } catch (Exception error) {
            fallback(job, "preparation failed");
            return false;
        } catch (Throwable error) {
            if (!job.terminal) finish(job, null, error);
            return false;
        }
        // A task may cancel itself or close the frontier during preparation.
        if (job.terminal) return false;
        if (job.ticket.future.isCancelled()) {
            cancelJob(job);
            return false;
        }
        job.snapshot = snapshot;
        return true;
    }

    private void finishPublished(Job job) {
        if (job.error != null || job.diff == null || job.diff.length == 0) {
            fallback(job, job.error == null ? "invalid result" : job.error);
            return;
        }
        try {
            T value = job.task.install(job.diff);
            if (!job.terminal) finish(job, value, null);
        } catch (DiffRejectedException error) {
            if (!job.terminal) {
                String detail = error.getMessage();
                fallback(job, detail == null || detail.isBlank() ? "installation rejected" : detail);
            }
        } catch (Throwable error) {
            if (!job.terminal) finish(job, null, error);
        }
    }

    private void fallback(Job job, String reason) {
        if (job.terminal) return;
        try {
            T value = job.task.fallback(reason);
            if (!job.terminal) finish(job, value, null);
        } catch (Throwable error) {
            if (!job.terminal) finish(job, null, error);
        }
    }

    private void finish(Job job, T value, Throwable error) {
        int id = job.ticket.id;
        CompletableFuture<T> future = job.ticket.future;
        release(job);
        jobs.set(id, null);
        frontier.installed(id);
        afterPass(() -> {
            if (error == null) future.complete(value);
            else future.completeExceptionally(error);
        });
    }

    private void release(Job job) {
        if (job.awaiting) {
            job.awaiting = false;
            inFlight--;
        }
        job.terminate();
    }

    private void cancelJob(Job job) {
        if (job.terminal) return;
        int id = job.ticket.id;
        CompletableFuture<T> future = job.ticket.future;
        release(job);
        jobs.set(id, null);
        frontier.cancel(id);
        afterPass(() -> future.cancel(false));
    }

    private void afterPass(Runnable completion) {
        if (!polling) {
            completion.run();
            return;
        }
        if (completions == null) completions = new ArrayList<>();
        completions.add(completion);
    }

    private void endPass() {
        polling = false;
        var ready = completions;
        completions = null;
        if (ready == null) return;
        // CompletableFuture can run ChunkMap's next status continuation on this stack.
        // Nothing in the frontier is still being mutated when a continuation runs.
        for (int i = 0; i < ready.size(); i++) ready.get(i).run();
    }

    /**
     * Server-thread emergency drain when transport polling cannot continue. Submitted jobs run
     * their remaining suffix; waiting jobs prepare only at READY and then run that suffix without
     * submitting. Every pending ticket settles and late callbacks are ignored. Fatal failures
     * retain their no-retry contract. No timer, worker callback or recursive poll is involved.
     */
    public void failPending(String reason) {
        if (polling) {
            REENTRANT_COUNT.incrementAndGet();
            throw new IllegalStateException("reentrant drain");
        }
        polling = true;
        try {
            for (int id = 0; id < jobs.size(); id++) {
                Job job = jobs.get(id);
                if (job == null || job.terminal) continue;
                if (job.ticket.future.isCancelled()) cancelJob(job);
                else if (job.awaiting) fallback(job, reason == null ? "transport polling unavailable" : reason);
            }
            int id;
            while ((id = frontier.pollReady()) >= 0) {
                Job job = jobs.get(id);
                if (job.ticket.future.isCancelled()) {
                    cancelJob(job);
                } else if (prepare(job)) {
                    job.snapshot = null;
                    fallback(job, reason == null ? "transport polling unavailable" : reason);
                }
            }
        } finally {
            endPass();
        }
    }

    /** Cancels pending and submitted jobs; late callbacks become no-ops. */
    public void close() {
        closed = true;
        for (int id = 0; id < jobs.size(); id++) {
            Job job = jobs.get(id);
            if (job != null) cancelJob(job);
        }
    }
}
