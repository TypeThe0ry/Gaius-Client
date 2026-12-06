package dev.gaius.browser.kernel.worldgen;

import dev.gaius.browser.BrowserIntegratedServerMain;
import dev.gaius.browser.kernel.FeaturesJobFrontier;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.concurrent.CompletableFuture;
import net.minecraft.SharedConstants;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.GenerationChunkHolder;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.WorldGenRegion;
import net.minecraft.util.RandomSource;
import net.minecraft.util.StaticCache2D;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.StructureManager;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.chunk.status.ChunkStep;
import net.minecraft.world.level.chunk.status.WorldGenContext;
import net.minecraft.world.level.levelgen.blending.Blender;

/** Optional status seam. Every mutation and future completion is dispatched through the owning server. */
public final class FeaturesStatus263 {
    private static final ArrayList<Slot> SLOTS = new ArrayList<>();
    private static final ArrayList<Dispatch> DISPATCHES = new ArrayList<>();
    private static final long TIMEOUT_NS = 15_000_000_000L;
    private static final int WATCHDOG_POLL_MS = 250;
    private static final int LIFECYCLE_DELAY_MS = 1000;
    private static final int MAX_PENDING_VERIFY = 8;
    private static final int VERIFY_INITIAL_DELAY_MS = 6000;
    private static final int VERIFY_INTERVAL_MS = 2500;
    private static final long VERIFY_BUSY_DEFER_NS = 3_000_000_000L;
    private static final long STATUS_PUBLISH_INTERVAL_NS = 500_000_000L;
    private static volatile boolean lostPoll;
    private static MinecraftServer lastDeferredServer;
    private static int firstPlayerTick = -1;
    private static long lastStatusPublishNs;
    private static boolean statusDirty;
    private static int nextKey = 1;
    /** Cumulative level/generator slots admitted to the FEATURES status path. */
    public static long featureGenerators;
    public static long dispatched;
    public static long submitted;
    public static long installed;
    public static long declined;
    public static long verified;
    public static long verifyMismatches;
    public static long verifyDeclined;
    public static long sequenceUnavailableErrors;
    public static long untaggedDeclineErrors;
    public static long untaggedVerifyErrors;
    public static final Map<String, Long> declinedByReason = new LinkedHashMap<>();
    public static final Map<String, Long> verifyDeclinedByReason = new LinkedHashMap<>();
    public static String lastVerify = "";
    public static String lastVerifyTag = "";
    public static String lastDecline = "";
    public static String lastDeclineTag = "";

    private FeaturesStatus263() {
    }

    /** Complete cumulative status retained across browser measurement resets. */
    public static String statusJson() {
        return "{\"featureGenerators\":" + featureGenerators + ",\"dispatched\":" + dispatched
                + ",\"installed\":" + installed + ",\"declined\":" + declined
                + ",\"verified\":" + verified + ",\"verifyMismatches\":" + verifyMismatches
                + ",\"verifyDeclined\":" + verifyDeclined + ",\"reentrant\":" + FeaturesJobFrontier.reentrantCount()
                + ",\"sequenceUnavailableErrors\":" + sequenceUnavailableErrors
                + ",\"untaggedDeclineErrors\":" + untaggedDeclineErrors
                + ",\"untaggedVerifyErrors\":" + untaggedVerifyErrors
                + ",\"errors\":" + (sequenceUnavailableErrors + untaggedDeclineErrors + untaggedVerifyErrors)
                + ",\"lastDecline\":\"" + lastDeclineTag + "\",\"declinedByReason\":" + reasonsJson(declinedByReason)
                + ",\"lastVerify\":\"" + lastVerifyTag + "\",\"verifyDeclinedByReason\":"
                + reasonsJson(verifyDeclinedByReason) + "}";
    }

    private static String reasonsJson(Map<String, Long> counts) {
        StringBuilder reasons = new StringBuilder("{");
        for (var entry : counts.entrySet()) {
            if (reasons.length() != 1) reasons.append(',');
            reasons.append('"').append(entry.getKey()).append("\":").append(entry.getValue());
        }
        return reasons.append('}').toString();
    }

    private static void recordVerificationResult(ChunkPos pos, FeaturesVerify263.Result verification) {
        if (verification.outcome == FeaturesVerify263.Outcome.MATCHED) verified++;
        else if (verification.outcome == FeaturesVerify263.Outcome.MISMATCH) verifyMismatches++;
        else verifyDeclined++;
        lastVerify = verification.firstDifference == null ? verification.reason : verification.firstDifference;
        recordVerificationStatus(verification.outcome, verification.reason);
        if (verification.firstDifference != null) {
            System.err.println("FEATURES_VERIFY " + pos + " " + verification.reason + " " + verification.firstDifference);
        }
    }

    private static void recordVerificationStatus(FeaturesVerify263.Outcome outcome, String reason) {
        lastVerifyTag = outcome == FeaturesVerify263.Outcome.MATCHED ? "MATCHED" : verificationTag(reason);
        if (outcome == FeaturesVerify263.Outcome.DECLINED) verifyDeclinedByReason.merge(lastVerifyTag, 1L, Long::sum);
        if (lastVerifyTag.equals("VERIFY_UNTAGGED_ERROR")) {
            untaggedVerifyErrors++;
            System.err.println("FEATURES_STATUS_ERROR VERIFY_UNTAGGED_ERROR reason=" + reason);
        }
    }

    private static String verificationTag(String reason) {
        if (reason == null) return "VERIFY_UNTAGGED_ERROR";
        return switch (reason) {
            case "VERIFY_ARGUMENTS", "VERIFY_REGION_ACCESS_UNAVAILABLE", "VERIFY_WINDOW_UNAVAILABLE",
                    "VERIFY_STRUCTURE_STATE_UNAVAILABLE", "VERIFY_STRUCTURE_STATE_UNSNAPSHOTTED",
                    "VERIFY_METADATA_UNSNAPSHOTTED", "VERIFY_LIGHT_BASELINE_UNSUPPORTED", "VERIFY_LEVEL_TIME_CHANGED",
                    "VERIFY_SUBTICK_CHANGED", "VERIFY_SNAPSHOT_CHANGED", "VERIFY_BASELINE_COPY_UNAVAILABLE",
                    "VERIFY_LIGHT_STATE_UNSNAPSHOTTED", "VERIFY_SOURCE_CHANGED", "VERIFY_SOURCE_REGION_CHANGED",
                    "VERIFY_LIGHT_BASELINE_CHANGED", "VERIFY_WORLD_MISMATCH", "VERIFY_DIFF_MISMATCH",
                    "VERIFY_REGION_RANDOM_UNCOPIED" -> reason;
            default -> reason.startsWith("VERIFY_ORACLE_ERROR:") ? "VERIFY_ORACLE_ERROR" : "VERIFY_UNTAGGED_ERROR";
        };
    }

    private static void publishStatus() {
        long now = System.nanoTime();
        if (lastStatusPublishNs != 0L && now - lastStatusPublishNs < STATUS_PUBLISH_INTERVAL_NS) {
            statusDirty = true;
            return;
        }
        publishStatusNow();
    }

    private static void publishStatusNow() {
        lastStatusPublishNs = System.nanoTime();
        statusDirty = false;
        long declineCount = lastDeclineTag.isEmpty() ? 0L : declinedByReason.getOrDefault(lastDeclineTag, 0L);
        long verifyDeclineCount = lastVerifyTag.isEmpty() ? 0L : verifyDeclinedByReason.getOrDefault(lastVerifyTag, 0L);
        if (!BrowserFeaturesKernel.publishCounters(featureGenerators, dispatched, installed, declined,
                verified, verifyMismatches, verifyDeclined, FeaturesJobFrontier.reentrantCount(),
                sequenceUnavailableErrors, untaggedDeclineErrors, untaggedVerifyErrors,
                lastDeclineTag, declineCount, lastVerifyTag, verifyDeclineCount)) {
            BrowserFeaturesKernel.publishStatus(statusJson());
        }
    }

    private static void reportSequenceUnavailable(String generator) {
        sequenceUnavailableErrors++;
        System.err.println("FEATURES_STATUS_ERROR FEATURE_SEQUENCE_UNAVAILABLE generator=" + generator);
        publishStatusNow();
    }

    private static void recordDecline(String reason) {
        String previousTag = lastDeclineTag;
        declined++;
        lastDecline = reason;
        lastDeclineTag = declineTag(lastDecline);
        declinedByReason.merge(lastDeclineTag, 1L, Long::sum);
        if (lastDeclineTag.equals("UNTAGGED_ERROR")) {
            untaggedDeclineErrors++;
            System.err.println("FEATURES_STATUS_ERROR UNTAGGED_ERROR reason=" + lastDecline);
            publishStatusNow();
            return;
        }
        if (!lastDeclineTag.equals(previousTag)) {
            publishStatusNow();
            return;
        }
        publishStatus();
    }

    /** Only protocol tags and registered structure identifiers cross the telemetry boundary. */
    private static String declineTag(String reason) {
        if (reason == null) return "UNTAGGED_ERROR";
        if (reason.startsWith(FeaturesDecorate263.UNSUPPORTED_STRUCTURE)) return reason;
        return switch (reason) {
            case "NEIGHBOUR_UNAVAILABLE", "NEIGHBOUR_STATUS_OR_BLENDER", "LIGHT_BRIGHTNESS_MISMATCH",
                    "STRUCTURE_STATE_UNAVAILABLE", "VERIFY_WORLD_MISMATCH", "VERIFY_DIFF_MISMATCH",
                    "REGION_RANDOM_UNAVAILABLE", "REGION_RANDOM_CONSUMED", "SUBTICK_UNAVAILABLE",
                    "GFIR_INITIALIZATION_FAILED", "FEATURE_SEMANTICS_UNAVAILABLE", "FEATURE_SEQUENCE_UNAVAILABLE",
                    "GFIR_COVERAGE_INVALID", "GFIR_REGISTRATION_FAILED" -> reason;
            case "timeout" -> "TIMEOUT";
            case "owner executor rejected poll" -> "OWNER_EXECUTOR_REJECTED";
            case "watchdog unavailable", "transport polling unavailable" -> "WATCHDOG_UNAVAILABLE";
            case "submission declined" -> "SUBMISSION_DECLINED";
            case "submission failed" -> "SUBMISSION_FAILED";
            case "invalid snapshot" -> "INVALID_SNAPSHOT";
            case "preparation failed" -> "PREPARATION_FAILED";
            case "invalid result" -> "INVALID_RESULT";
            case "installation rejected", "invalid FDF1" -> "INSTALLATION_REJECTED";
            default -> {
                if (kernelDeclineStartsWith(reason, "FSN_STRUCTURE_REFERENCE_INVALID:"))
                    yield "FSN_STRUCTURE_REFERENCE_INVALID";
                if (kernelDeclineStartsWith(reason, "unsupported: WALL_CAP_UNPROVEN:"))
                    yield "WALL_CAP_UNPROVEN";
                if (reason.startsWith("transient:features-declined:") || reason.startsWith("features-declined:"))
                    yield "KERNEL_DECLINED";
                if (reason.startsWith("transient:needs-vanilla:") || reason.startsWith("transient:features generator unavailable"))
                    yield "KERNEL_UNAVAILABLE";
                if (reason.startsWith("transient:features-")) yield "TRANSPORT_REJECTED";
                if (reason.startsWith("FDF1 commit rolled back at operation ")) yield "INSTALLATION_REJECTED";
                yield "UNTAGGED_ERROR";
            }
        };
    }

    private static boolean kernelDeclineStartsWith(String reason, String detail) {
        return reason.startsWith("transient:features-declined:" + detail)
                || reason.startsWith("features-declined:native-strict:" + detail);
    }

    private static final class PendingVerify {
        final FeaturesStructurePhase263 phase;
        final FeaturesCountingRandom263.State regionRandom;
        final byte[] snapshot;
        final byte[] diff;
        final ChunkPos pos;

        PendingVerify(FeaturesStructurePhase263 phase, FeaturesCountingRandom263.State regionRandom,
                byte[] snapshot, byte[] diff, ChunkPos pos) {
            this.phase = phase;
            this.regionRandom = regionRandom;
            this.snapshot = snapshot;
            this.diff = diff;
            this.pos = pos;
        }
    }

    private static final class Slot {
        final ServerLevel level;
        final ChunkGenerator generator;
        final FeaturesRangeAccess263 range;
        final java.util.concurrent.Executor executor;
        FeaturesJobFrontier<ChunkAccess> frontier = new FeaturesJobFrontier<>();
        final ArrayDeque<PendingVerify> verifyQueue = new ArrayDeque<>();
        final int key = nextKey++;
        boolean initialized;
        boolean pumping;
        String reason;
        long lastVerifyAtNs;
        volatile boolean pollScheduled;
        volatile boolean completionWakeScheduled;
        volatile boolean verifyScheduled;
        volatile boolean dispatchFailed;
        volatile boolean lifecycleScheduled;
        volatile boolean retired;

        Slot(ServerLevel level, ChunkGenerator generator, FeaturesRangeAccess263 range, java.util.concurrent.Executor executor) {
            this.level = level;
            this.generator = generator;
            this.range = range;
            this.executor = executor;
        }
    }

    private static final class Dispatch {
        final MinecraftServer server;
        final CompletableFuture<ChunkAccess> result = new CompletableFuture<>();

        Dispatch(MinecraftServer server) {
            this.server = server;
        }
    }

    /** Called on the owner before shutdown stops pumping the generation executor. */
    public static void closeServer(MinecraftServer server) {
        if (server == null) return;
        if (!server.isSameThread()) throw new IllegalStateException("features shutdown outside owner");
        if (server.isRunning() && !server.isStopped()) {
            throw new IllegalStateException("features shutdown before owner stopping");
        }
        ArrayList<Dispatch> pending = new ArrayList<>();
        ArrayList<Slot> owned = new ArrayList<>();
        synchronized (SLOTS) {
            for (int i = DISPATCHES.size() - 1; i >= 0; i--) {
                Dispatch dispatch = DISPATCHES.get(i);
                if (dispatch.server == server) {
                    pending.add(dispatch);
                    DISPATCHES.remove(i);
                }
            }
            for (int i = SLOTS.size() - 1; i >= 0; i--) {
                Slot slot = SLOTS.get(i);
                if (slot.level.getServer() == server) owned.add(slot);
            }
        }
        for (int i = 0; i < pending.size(); i++) {
            pending.get(i).result.completeExceptionally(
                    new java.util.concurrent.CancellationException("features owner shutdown before dispatch"));
        }
        for (int i = 0; i < owned.size(); i++) retireSlot(owned.get(i));
        if (lastDeferredServer == server) {
            lastDeferredServer = null;
            firstPlayerTick = -1;
        }
        if (statusDirty) publishStatusNow();
    }

    private static boolean shouldDeferForWorldEntry(MinecraftServer server) {
        if (server.getPlayerCount() <= 0) return true;
        int tick = server.getTickCount();
        if (lastDeferredServer != server || firstPlayerTick < 0) {
            lastDeferredServer = server;
            firstPlayerTick = tick;
        }
        int deferTicks = BrowserFeaturesKernel.deferTicksAfterPlayerJoin();
        return deferTicks > 0 && (tick - firstPlayerTick) < deferTicks;
    }

    /** The server keeps polling even if both FEATURES timer chains lose their next owner turn. */
    public static void recoverLostPolls(MinecraftServer server) {
        if (!lostPoll || !server.isSameThread() || !server.isRunning() || server.isStopped()) return;
        ArrayList<Slot> ready = new ArrayList<>();
        synchronized (SLOTS) {
            lostPoll = false;
            for (Slot slot : SLOTS) {
                if (slot.retired || !slot.dispatchFailed || slot.pollScheduled) continue;
                if (slot.level.getServer() == server && !slot.pumping) ready.add(slot);
                else lostPoll = true;
            }
        }
        for (Slot slot : ready) {
            if (!slot.retired && slot.dispatchFailed && !slot.pollScheduled) pump(slot);
        }
    }

    /** Null leaves the original status method and its region allocation untouched. */
    public static CompletableFuture<ChunkAccess> generate(WorldGenContext context, ChunkStep step,
            StaticCache2D<GenerationChunkHolder> cache, ChunkAccess chunk) {
        if (!BrowserFeaturesKernel.available() || !BrowserFeaturesKernel.mirrorApproved()) return null;
        if (context == null || step == null || cache == null || chunk == null || SharedConstants.DEBUG_DISABLE_FEATURES) return null;
        ServerLevel level = context.level();
        ChunkGenerator generator = context.generator();
        if (level == null || !(generator instanceof FeaturesRangeAccess263 range)
                || !(chunk instanceof ProtoChunk) || SharedConstants.debugVoidTerrain(chunk.getPos())) return null;
        if (FeaturesCoverage263.preflightReason(generator, level) != null) return null;
        var server = level.getServer();
        var executor = context.mainThreadExecutor();
        if (server == null || executor == null) return null;
        if (!server.isRunning() || server.isStopped()) {
            return CompletableFuture.failedFuture(new java.util.concurrent.CancellationException("features owner stopped before admission"));
        }
        if (BrowserFeaturesKernel.deferUntilWorldEntered() && shouldDeferForWorldEntry(server)) return null;
        if (server.isSameThread()) return generateOwned(level, generator, range, executor, step, cache, chunk);
        Dispatch dispatch = new Dispatch(server);
        CompletableFuture<ChunkAccess> result = dispatch.result;
        synchronized (SLOTS) {
            if (!server.isRunning() || server.isStopped()) {
                result.completeExceptionally(new java.util.concurrent.CancellationException("features owner stopped before enqueue"));
                return result;
            }
            DISPATCHES.add(dispatch);
        }
        try {
            executor.execute(() -> {
                try {
                    synchronized (SLOTS) { DISPATCHES.remove(dispatch); }
                    if (result.isDone()) return;
                    if (level.getServer() != server || !server.isRunning() || server.isStopped()) {
                        result.completeExceptionally(new java.util.concurrent.CancellationException("features owner stopped before dispatch"));
                        return;
                    }
                    CompletableFuture<ChunkAccess> owned = generateOwned(level, generator, range, executor, step, cache, chunk);
                    owned.whenComplete((value, error) -> {
                        if (error == null) result.complete(value);
                        else result.completeExceptionally(error);
                    });
                } catch (Throwable error) {
                    result.completeExceptionally(error);
                }
            });
            BrowserIntegratedServerMain.wakeServerForPoll();
        } catch (Throwable error) {
            synchronized (SLOTS) { DISPATCHES.remove(dispatch); }
            result.completeExceptionally(error);
        }
        return result;
    }

    private static CompletableFuture<ChunkAccess> generateOwned(ServerLevel level, ChunkGenerator generator,
            FeaturesRangeAccess263 range, java.util.concurrent.Executor executor, ChunkStep step, StaticCache2D<GenerationChunkHolder> cache, ChunkAccess chunk) {
        Slot slot = null;
        synchronized (SLOTS) {
            for (int i = 0; i < SLOTS.size(); i++) {
                Slot candidate = SLOTS.get(i);
                if (!candidate.retired && candidate.level == level && candidate.generator == generator) slot = candidate;
            }
            if (slot == null) {
                slot = new Slot(level, generator, range, executor);
                SLOTS.add(slot);
                featureGenerators++;
                publishStatusNow();
            }
        }
        WorldGenRegion region = new WorldGenRegion(level, cache, step, chunk);
        if (!(region instanceof FeaturesRegionAccess263 access)) {
            generator.applyBiomeDecoration(region, chunk, level.structureManager().forWorldGenRegion(region));
            Blender.generateBorderTicks(region, chunk);
            return CompletableFuture.completedFuture(chunk);
        }
        StructureManager structures = level.structureManager().forWorldGenRegion(region);
        Task task = new Task(slot, region, access, structures, chunk);
        var ticket = slot.frontier.register(chunk.getPos().x(), chunk.getPos().z(), TIMEOUT_NS, task);
        pump(slot);
        return ticket.future();
    }

    /** Only the owner pumps. Nested status/queued tasks may admit work but cannot start another pass. */
    private static void pump(Slot slot) {
        if (slot.retired || slot.pumping) return;
        slot.pumping = true;
        try {
            if (slot.dispatchFailed) {
                slot.dispatchFailed = false;
                slot.frontier.failPending("owner executor rejected poll");
            } else {
                slot.frontier.poll(System.nanoTime());
            }
            if (!slot.retired && slot.frontier.unfinished() != 0 && !schedulePoll(slot)) {
                // No watchdog is available. Drain on the owner, including work admitted by the
                // just-settled futures. Never install/fallback recursively from a continuation.
                do {
                    slot.frontier.failPending("watchdog unavailable");
                } while (!slot.retired && slot.frontier.unfinished() != 0);
            }
            if (!slot.retired && slot.frontier.unfinished() == 0) {
                slot.frontier = new FeaturesJobFrontier<>();
                if (statusDirty) publishStatusNow();
            }
        } catch (IllegalStateException error) {
            if (error.getMessage() != null && error.getMessage().contains("reentrant")) {
                BrowserFeaturesKernel.recordReentrant(error.getMessage());
                publishStatusNow();
            }
            throw error;
        } finally {
            slot.pumping = false;
            scheduleLifecycle(slot);
        }
    }

    private static boolean schedulePoll(Slot slot) {
        if (slot.pollScheduled) return true;
        slot.pollScheduled = true;
        if (BrowserWorldgenKernel.scheduleReliableTimeout(() -> dispatchPoll(slot), WATCHDOG_POLL_MS)) return true;
        slot.pollScheduled = false;
        return false;
    }

    private static void scheduleCompletionWake(Slot slot) {
        if (slot.retired || slot.pumping || slot.completionWakeScheduled) return;
        slot.completionWakeScheduled = true;
        try {
            slot.executor.execute(() -> {
                if (slot.retired) return;
                slot.completionWakeScheduled = false;
                var server = slot.level.getServer();
                if (server == null || !server.isRunning()) {
                    retireSlot(slot);
                    return;
                }
                pump(slot);
            });
            BrowserIntegratedServerMain.wakeServerForPoll();
        } catch (Throwable error) {
            slot.completionWakeScheduled = false;
        }
    }

    private static void dispatchPoll(Slot slot) {
        if (slot.retired) return;
        try {
            slot.executor.execute(() -> {
                if (slot.retired) return;
                slot.pollScheduled = false;
                var server = slot.level.getServer();
                if (server == null || !server.isRunning()) {
                    retireSlot(slot);
                    return;
                }
                pump(slot);
            });
            BrowserIntegratedServerMain.wakeServerForPoll();
        } catch (Throwable error) {
            slot.dispatchFailed = true;
            if (!BrowserWorldgenKernel.scheduleReliableTimeout(() -> dispatchPoll(slot), 16)) {
                synchronized (SLOTS) {
                    slot.pollScheduled = false;
                    if (!slot.retired) lostPoll = true;
                }
            }
        }
    }

    private static void enqueueBackgroundVerify(Slot slot, FeaturesStructurePhase263 phase,
            FeaturesCountingRandom263.State regionRandom, byte[] snapshot, byte[] diff, ChunkPos pos) {
        if (slot.retired || snapshot == null || diff == null) return;
        if (slot.verifyQueue.size() >= MAX_PENDING_VERIFY) {
            slot.verifyQueue.pollFirst();
        }
        slot.verifyQueue.addLast(new PendingVerify(phase, regionRandom, snapshot, diff, pos));
        scheduleBackgroundVerify(slot, slot.lastVerifyAtNs == 0L ? VERIFY_INITIAL_DELAY_MS : VERIFY_INTERVAL_MS);
    }

    private static void scheduleBackgroundVerify(Slot slot, int delayMs) {
        if (slot.retired || slot.verifyScheduled || slot.verifyQueue.isEmpty()) return;
        slot.verifyScheduled = true;
        if (!BrowserWorldgenKernel.scheduleReliableTimeout(() -> dispatchBackgroundVerify(slot), delayMs)) {
            slot.verifyScheduled = false;
        }
    }

    private static void dispatchBackgroundVerify(Slot slot) {
        if (slot.retired) return;
        try {
            slot.executor.execute(() -> {
                if (slot.retired) return;
                slot.verifyScheduled = false;
                var server = slot.level.getServer();
                if (server == null || !server.isRunning()) {
                    retireSlot(slot);
                    return;
                }
                if (slot.verifyQueue.isEmpty()) return;
                long now = System.nanoTime();
                if (slot.frontier.unfinished() > 0 && slot.lastVerifyAtNs != 0L
                        && now - slot.lastVerifyAtNs < VERIFY_BUSY_DEFER_NS) {
                    scheduleBackgroundVerify(slot, VERIFY_INTERVAL_MS);
                    return;
                }
                PendingVerify item = slot.verifyQueue.pollFirst();
                if (item != null) {
                    slot.lastVerifyAtNs = now;
                    FeaturesVerify263.Result verification = FeaturesVerify263.verifyOffline(
                            slot.level, slot.generator, slot.range, item.phase, item.regionRandom,
                            item.snapshot, item.diff);
                    recordVerificationResult(item.pos, verification);
                    if (verification.outcome == FeaturesVerify263.Outcome.MISMATCH) publishStatusNow();
                    else publishStatus();
                }
                if (!slot.verifyQueue.isEmpty()) {
                    scheduleBackgroundVerify(slot, VERIFY_INTERVAL_MS);
                }
            });
            BrowserIntegratedServerMain.wakeServerForPoll();
        } catch (Throwable error) {
            slot.verifyScheduled = false;
        }
    }

    /** Owner-thread cleanup; timer callbacks never mutate the frontier or world directly. */
    private static void retireSlot(Slot slot) {
        slot.retired = true;
        slot.pollScheduled = false;
        slot.completionWakeScheduled = false;
        slot.verifyScheduled = false;
        slot.lifecycleScheduled = false;
        slot.verifyQueue.clear();
        slot.frontier.close();
        synchronized (SLOTS) {
            SLOTS.remove(slot);
        }
        if (statusDirty) publishStatusNow();
    }

    /** Idle slots need their own wakeup: no subsequent generation may occur after the world stops. */
    private static void scheduleLifecycle(Slot slot) {
        if (slot.retired || slot.lifecycleScheduled) return;
        slot.lifecycleScheduled = true;
        if (!BrowserWorldgenKernel.scheduleReliableTimeout(() -> dispatchLifecycle(slot), LIFECYCLE_DELAY_MS)) {
            slot.lifecycleScheduled = false;
            // With no pending job it is safe to discard this cache on its owner immediately.
            if (slot.frontier.unfinished() == 0) retireSlot(slot);
        }
    }

    private static void dispatchLifecycle(Slot slot) {
        if (slot.retired) return;
        try {
            slot.executor.execute(() -> {
                if (slot.retired) return;
                slot.lifecycleScheduled = false;
                var server = slot.level.getServer();
                if (server == null || !server.isRunning()) {
                    retireSlot(slot);
                    return;
                }
                // The watchdog lost both its owner dispatch and its retry timer. This owner turn
                // can drain it safely; pump also renews the lifecycle timer for any remaining work.
                if (slot.dispatchFailed && !slot.pollScheduled) pump(slot);
                else scheduleLifecycle(slot);
            });
            BrowserIntegratedServerMain.wakeServerForPoll();
        } catch (Throwable error) {
            // A rejected owner cannot safely run fallback or cancellation on this timer thread.
            // Retain the slot and retry; permanent rejection requires the owner to recover.
            slot.lifecycleScheduled = BrowserWorldgenKernel.scheduleReliableTimeout(
                    () -> dispatchLifecycle(slot), LIFECYCLE_DELAY_MS);
        }
    }

    private static final class Task implements FeaturesJobFrontier.Task<ChunkAccess> {
        final Slot slot;
        final WorldGenRegion region;
        final FeaturesRegionAccess263 access;
        final StructureManager structures;
        final ChunkAccess center;
        final ChunkAccess[] chunks = new ChunkAccess[9];
        byte[] snapshot;
        FeaturesCountingRandom263.State regionRandom;
        boolean prefix;
        FeaturesStructurePhase263 phase;
        boolean lightReplay;
        boolean featuresLightReplay;
        final ChunkStatus[] statuses = new ChunkStatus[9];
        String reason;

        Task(Slot slot, WorldGenRegion region, FeaturesRegionAccess263 access,
                StructureManager structures, ChunkAccess center) {
            this.slot = slot;
            this.region = region;
            this.access = access;
            this.structures = structures;
            this.center = center;
        }

        @Override
        public byte[] prepare() throws Exception {
            initialize();
            if (slot.reason != null) { reason = slot.reason; return null; }
            for (int k = 0; k < 9; k++) {
                ChunkAccess chunk = region.getChunk(center.getPos().x() + k % 3 - 1, center.getPos().z() + k / 3 - 1);
                chunks[k] = chunk;
                if (chunk == null) { reason = "NEIGHBOUR_UNAVAILABLE"; return null; }
                // The region gate promises terrain availability, and a neighbour can already have initialized lighting.
                ChunkStatus status = chunk.getPersistedStatus();
                statuses[k] = status;
                if (chunk.getClass() != ProtoChunk.class || !status.isOrAfter(ChunkStatus.TERRAIN)
                        || status.isAfter(ChunkStatus.INITIALIZE_LIGHT) || chunk.getBlendingData() != null
                        || chunk.isUpgrading() || chunk.getBelowZeroRetrogen() != null) {
                    reason = "NEIGHBOUR_STATUS_OR_BLENDER";
                    return null;
                }
                lightReplay |= status == ChunkStatus.INITIALIZE_LIGHT;
                if (k != 4 && status == ChunkStatus.FEATURES) featuresLightReplay = true;
            }
            phase = FeaturesStructurePhase263.plan(region, structures, center);
            reason = phase.decline();
            if (reason != null) return null;
            RandomSource original = access.gaius$regionRandom();
            if (original == null) { reason = "REGION_RANDOM_UNAVAILABLE"; return null; }
            FeaturesCountingRandom263 counting = new FeaturesCountingRandom263(original);
            access.gaius$setRegionRandom(counting);
            try {
                int end = FeaturesMutations263.enabled("skip-structure-phase") ? FeaturesDecorate263.SUFFIX_FROM : phase.suffixFrom();
                slot.range.gaius$applyBiomeDecorationRange(region, center, structures, 0, end);
                prefix = true;
            } catch (Throwable error) {
                throw new FeaturesJobFrontier.FatalException("vanilla prefix failed after possible writes", error);
            } finally {
                access.gaius$setRegionRandom(original);
            }
            if (counting.draws() != 0) {
                regionRandom = counting.continuation();
                if (regionRandom == null) { reason = "REGION_RANDOM_CONSUMED"; return null; }
            }
            long subTick = access.gaius$subTickCount();
            if (subTick < 0) { reason = "SUBTICK_UNAVAILABLE"; return null; }
            int flags = structures.shouldGenerateStructures() ? FeaturesCodec263.FLAG_GENERATE_STRUCTURES : 0;
            if (lightReplay) flags |= FeaturesCodec263.FLAG_LIGHT_REPLAY;
            if (featuresLightReplay) flags |= FeaturesCodec263.FLAG_LIGHT_REPLAY_FEATURES;
            snapshot = FeaturesCodec263.encodeSnapshot(slot.level, chunks, subTick, flags,
                    FeaturesCodec263.mutate("drop-ticks"), phase.frame(), regionRandom);
            return snapshot;
        }

        private void initialize() {
            if (slot.initialized) return;
            slot.initialized = true;
            slot.reason = "GFIR_INITIALIZATION_FAILED";
            int semantics = BrowserFeaturesKernel.semanticsCode();
            if (semantics < 0) { slot.reason = "FEATURE_SEMANTICS_UNAVAILABLE"; return; }
            var features = slot.range.gaius$featuresPerStep();
            if (features == null) {
                slot.reason = "FEATURE_SEQUENCE_UNAVAILABLE";
                reportSequenceUnavailable(slot.generator.getClass().getName());
                return;
            }
            var baked = WorldgenFeatureExport263.bakeForRuntime(slot.generator, slot.level.registryAccess(), features, semantics);
            if (baked == null || baked.image == null || baked.unboundTags == null || baked.unresolvedReferences == null
                    || baked.misclassifiedTypes == null || !baked.sequenceMatches || !baked.unboundTags.isEmpty() || !baked.unresolvedReferences.isEmpty()
                    || !baked.misclassifiedTypes.isEmpty() || baked.codecRoundTripMismatches != 0) {
                slot.reason = "GFIR_COVERAGE_INVALID";
                return;
            }
            slot.reason = BrowserFeaturesKernel.register(slot.key, baked.image) ? null : "GFIR_REGISTRATION_FAILED";
        }

        @Override
        public boolean submit(byte[] snapshot, FeaturesJobFrontier.Callback callback) {
            submitted++;
            dispatched++;
            publishStatus();
            return BrowserFeaturesKernel.submit(slot.key, center.getPos().x(), center.getPos().z(), snapshot, 0,
                    (diff, error) -> {
                        callback.complete(diff, error);
                        scheduleCompletionWake(slot);
                    });
        }

        @Override
        public ChunkAccess install(byte[] diff) throws Exception {
            if (regionRandom != null && !regionRandom.equals(FeaturesCountingRandom263.capture(access.gaius$regionRandom()))) {
                throw new FeaturesJobFrontier.DiffRejectedException("REGION_RANDOM_CONSUMED", null);
            }
            boolean liveLightReplay = lightReplay;
            for (int k = 0; k < chunks.length; k++) {
                ChunkStatus current = chunks[k].getPersistedStatus();
                if (current == statuses[k]) continue;
                // INITIALIZE_LIGHT has dependency radius 0 and only attaches the light engine without
                // mutating blocks, heightmaps, block entities or ticks. Because FLAG_LIGHT_REPLAY_FEATURES
                // recorded FLR1 writes and brightness reads for FEATURES neighbours, we can replay onto
                // newly initialized neighbours after checking live brightness instead of falling back.
                if (k != 4 && featuresLightReplay
                        && statuses[k] == ChunkStatus.FEATURES
                        && current == ChunkStatus.INITIALIZE_LIGHT
                        && chunks[k].getClass() == ProtoChunk.class
                        && chunks[k].getBlendingData() == null
                        && !chunks[k].isUpgrading()
                        && chunks[k].getBelowZeroRetrogen() == null) {
                    liveLightReplay = true;
                    continue;
                }
                throw new FeaturesJobFrontier.DiffRejectedException("NEIGHBOUR_STATUS_OR_BLENDER", null);
            }
            FeaturesLightReplay263.Result lighting = null;
            FeaturesCodec263.PreparedDiff prepared;
            int diffStart = 0;
            int diffEnd = diff.length;
            boolean workerCheckedHeightmaps = false;
            boolean workerCheckedLightReplay = false;
            try {
                FeaturesWorkerHeightmaps263.Result heightmaps = FeaturesWorkerHeightmaps263.unwrap(diff, chunks);
                boolean allowWorkerChecks = BrowserFeaturesKernel.useWorkerHeightmapChecks();
                if (heightmaps != null) {
                    workerCheckedHeightmaps = heightmaps.matches() && allowWorkerChecks;
                    workerCheckedLightReplay = heightmaps.lightReplayChecked() && allowWorkerChecks;
                    diffStart = heightmaps.diffStart();
                    diffEnd = heightmaps.diffEnd();
                }
                if (lightReplay || featuresLightReplay) {
                    lighting = FeaturesLightReplay263.decode(diff, diffStart, diffEnd, chunks, region,
                            featuresLightReplay);
                    diffEnd = lighting.diffEnd();
                }
            } catch (RuntimeException error) {
                throw new FeaturesJobFrontier.DiffRejectedException("invalid FDF1", error);
            }
            if (liveLightReplay && lighting != null && !lighting.matchesBrightness(region)) {
                // FLR1 records the kernel's assumed branches. Re-run the suffix with live brightness if one differs.
                throw new FeaturesJobFrontier.DiffRejectedException("LIGHT_BRIGHTNESS_MISMATCH", null);
            }
            try {
                prepared = FeaturesCodec263.prepareDiff(slot.level, chunks, diff, diffStart, diffEnd,
                        liveLightReplay ? lighting : null, workerCheckedHeightmaps, workerCheckedLightReplay);
            } catch (RuntimeException error) {
                throw new FeaturesJobFrontier.DiffRejectedException("invalid FDF1", error);
            }
            boolean verifyEnabled = BrowserFeaturesKernel.verifyEnabled();
            byte[] verifyDiff = verifyEnabled
                    ? (diffStart == 0 && diffEnd == diff.length ? diff : java.util.Arrays.copyOfRange(diff, diffStart, diffEnd))
                    : null;
            FeaturesVerify263.Result verification = verifyEnabled
                    && !BrowserFeaturesKernel.verifyBackground()
                    ? FeaturesVerify263.verifyWithRegionRandom(slot.level, slot.generator, slot.range, region,
                            structures, phase, regionRandom, chunks, snapshot, verifyDiff) : null;
            if (verification != null && verification.outcome == FeaturesVerify263.Outcome.MISMATCH) {
                recordVerification(verification);
                throw new FeaturesJobFrontier.DiffRejectedException(verification.reason, null);
            }
            try {
                prepared.install(new FeaturesCodec263.InstallStats());
            } catch (FeaturesCodec263.InstallRolledBackException error) {
                throw new FeaturesJobFrontier.DiffRejectedException(error.getMessage(), error);
            }
            // Live light-engine tasks cannot be rolled back. Replay only after the reversible transaction succeeds.
            if (liveLightReplay && lighting != null) lighting.apply();
            if (verification != null) recordVerification(verification);
            else if (verifyEnabled && BrowserFeaturesKernel.verifyBackground()) {
                enqueueBackgroundVerify(slot, phase, regionRandom, snapshot, verifyDiff, center.getPos());
            }
            snapshot = null;
            installed++;
            publishStatus();
            Blender.generateBorderTicks(region, center);
            return center;
        }

        private void recordVerification(FeaturesVerify263.Result verification) {
            recordVerificationResult(center.getPos(), verification);
        }

        @Override
        public ChunkAccess fallback(String failure) {
            snapshot = null;
            recordDecline(reason == null ? failure : reason);
            if (prefix) slot.range.gaius$applyBiomeDecorationRange(region, center, structures, phase.suffixFrom(), Integer.MAX_VALUE);
            else slot.generator.applyBiomeDecoration(region, center, structures);
            Blender.generateBorderTicks(region, center);
            return center;
        }
    }
}
