package dev.gaius.browser.kernel.worldgen;

import dev.gaius.browser.JsArrays;
import org.teavm.jso.JSBody;
import org.teavm.jso.JSFunctor;
import org.teavm.jso.JSObject;
import org.teavm.jso.typedarrays.Int8Array;

/**
 * Diagnostic FEATURES transport through the worldgen facade, behind its profile capability and
 * explicit opt-in. The worldgen mirror must be enabled; capability is not a separate FEATURES
 * mirror approval. Production status hooks must establish that approval before installing results.
 *
 * <p>Completion runs on the host callback stack and only copies the result into a Java array.
 * Callers must only record the bytes and readiness flags there; world mutation, future completion
 * and server wake belong to the caller's server-thread handoff. This bridge installs no status hook.
 */
public final class BrowserFeaturesKernel {
    private static final int MAX_GFIR_BYTES = 4 * 1024 * 1024;
    private static final int MAX_SNAPSHOT_BYTES = 64 * 1024 * 1024;
    private static final int MAX_RESULT_BYTES = 64 * 1024 * 1024;

    private BrowserFeaturesKernel() {
    }

    /** Exactly one of {@code diff} and {@code error} is non-null. Mode 2 returns decode diagnostics. */
    public interface Callback {
        void complete(byte[] diff, String error);
    }

    public static boolean available() {
        try {
            return availableNative();
        } catch (Throwable error) {
            return false;
        }
    }

    /** Profile-owned feature semantics; unknown or malformed values decline with -1. */
    public static int semanticsCode() {
        try {
            return semanticsCodeNative();
        } catch (Throwable error) {
            return -1;
        }
    }

    /** Diagnostic only; absent from timing arms unless explicitly requested by the page. */
    public static boolean verifyEnabled() {
        try { return verifyEnabledNative(); }
        catch (Throwable error) { return false; }
    }

    /** True in browser runtime unless ?verifySync=1 is set; keeps verify from blocking world entry. */
    public static boolean verifyBackground() {
        try { return verifyBackgroundNative(); }
        catch (Throwable error) { return false; }
    }

    /** True in browser runtime unless ?featuresEagerInit=1; keeps GFIR bake from blocking initial world entry. */
    public static boolean deferUntilWorldEntered() {
        try { return deferUntilWorldEnteredNative(); }
        catch (Throwable error) { return false; }
    }

    /** Number of server ticks to wait after player login before activating FEATURES (default 20, 0 when eager). */
    public static int deferTicksAfterPlayerJoin() {
        try { return deferTicksAfterPlayerJoinNative(); }
        catch (Throwable error) { return 0; }
    }

    /** True while parked on the title screen when the page enabled FEATURES opt-in prewarm. */
    public static boolean prewarmEnabled() {
        try { return prewarmEnabledNative(); }
        catch (Throwable error) { return false; }
    }

    /** Records a Java-side reentrant detection on the worker telemetry global while preserving logs. */
    public static void recordReentrant(String kind) {
        try { recordReentrantNative(kind); }
        catch (Throwable ignored) { }
    }

    /** Separate production approval; diagnostic transport still uses the worldgen mirror. */
    public static boolean mirrorApproved() {
        try {
            return mirrorApprovedNative();
        } catch (Throwable error) {
            return false;
        }
    }

    /** Cumulative FEATURES status consumed by the server Worker's browser telemetry snapshots. */
    public static void publishStatus(String statusJson) {
        try { publishStatusNative(statusJson); }
        catch (Throwable ignored) {
            // Telemetry cannot change generation or fallback behavior when the host is unavailable.
        }
    }

    /** Direct counter publication without JSON string formatting or JS JSON.parse on the hot path. */
    public static boolean publishCounters(long featureGenerators, long dispatched, long installed, long declined,
            long verified, long verifyMismatches, long verifyDeclined, long reentrant,
            long sequenceUnavailableErrors, long untaggedDeclineErrors, long untaggedVerifyErrors,
            String lastDecline, long lastDeclineCount, String lastVerify, long lastVerifyCount) {
        try {
            return publishCountersNative((double) featureGenerators, (double) dispatched, (double) installed,
                    (double) declined, (double) verified, (double) verifyMismatches, (double) verifyDeclined,
                    (double) reentrant, (double) sequenceUnavailableErrors, (double) untaggedDeclineErrors,
                    (double) untaggedVerifyErrors, lastDecline == null ? "" : lastDecline, (double) lastDeclineCount,
                    lastVerify == null ? "" : lastVerify, (double) lastVerifyCount);
        } catch (Throwable ignored) {
            return false;
        }
    }

    /** Copies the bounded GFIR image before the asynchronous facade can retain it. */
    public static boolean register(int key, byte[] image) {
        if (image == null || image.length == 0 || image.length > MAX_GFIR_BYTES || !available()) return false;
        try {
            return registerNative(key, JsArrays.int8(image), MAX_GFIR_BYTES);
        } catch (Throwable error) {
            return false;
        }
    }

    public static boolean usable(int key) {
        if (!available()) return false;
        try {
            return usableNative(key);
        } catch (Throwable error) {
            return false;
        }
    }

    /**
     * Returns whether the job was forwarded. A non-null callback settles exactly once, including
     * synchronous rejection; a null callback returns false without submitting. Modes are the
     * kernel's strict (0), diagnostic partial (1), and decode-only (2) modes.
     */
    public static boolean submit(int key, int chunkX, int chunkZ, byte[] snapshot, int mode, Callback callback) {
        if (callback == null) return false;
        Completion completion = new Completion(callback);
        if (snapshot == null || snapshot.length == 0 || snapshot.length > MAX_SNAPSHOT_BYTES || mode < 0 || mode > 2) {
            completion.fail("transient:features-invalid-input");
            return false;
        }
        if (!usable(key)) {
            completion.fail("transient:needs-vanilla:features kernel unavailable");
            return false;
        }
        try {
            return submitNative(key, chunkX, chunkZ, JsArrays.int8(snapshot), mode, MAX_SNAPSHOT_BYTES,
                    MAX_RESULT_BYTES, completion::result, completion::fail);
        } catch (Throwable error) {
            completion.fail("transient:features-bridge-failed");
            return false;
        }
    }

    private static final class Completion {
        private final Callback callback;
        private boolean settled;

        private Completion(Callback callback) {
            this.callback = callback;
        }

        private void result(Int8Array bytes) {
            if (settled) return;
            byte[] copy;
            try {
                if (bytes == null || bytes.getLength() == 0 || bytes.getLength() > MAX_RESULT_BYTES) {
                    fail("transient:features-invalid-result");
                    return;
                }
                if (JsArrays.LINEAR_MEMORY) {
                    copy = bytes.copyToJavaArray();
                } else {
                    copy = new byte[bytes.getLength()];
                    Int8Array output = JsArrays.int8Output(copy);
                    copyNative(bytes, output);
                    JsArrays.readBack(output, copy);
                }
            } catch (Throwable error) {
                fail("transient:features-result-copy-failed");
                return;
            }
            deliver(copy, null);
        }

        private void fail(String error) {
            deliver(null, error == null ? "transient:features-bridge-failed" : error);
        }

        private void deliver(byte[] bytes, String error) {
            if (settled) return;
            settled = true;
            try {
                callback.complete(bytes, error);
            } catch (Throwable ignored) {
                // A caller cannot trigger a second completion by throwing from its callback.
            }
        }
    }

    @JSFunctor
    private interface ResultCallback extends JSObject {
        void accept(Int8Array bytes);
    }

    @JSFunctor
    private interface ErrorCallback extends JSObject {
        void accept(String error);
    }

    @JSBody(script = """
            var scope = typeof globalThis !== 'undefined' ? globalThis : self;
            var k = scope.GaiusWorldgenKernel;
            var mirror = scope.GaiusKernelMirror;
            return !!mirror && typeof mirror.enabled === 'function' && mirror.enabled('worldgen') === true
                && !!k && typeof k.featuresEnabled === 'function' && k.featuresEnabled() === true
                && typeof k.usable === 'function' && k.usable() === true;
            """)
    private static native boolean availableNative();

    @JSBody(script = """
            var scope = typeof globalThis !== 'undefined' ? globalThis : self;
            var config = scope.__gaiusWorldgenKernelConfig;
            var code = config && config.featuresSemanticsCode;
            if (code === undefined) code = scope.__gaiusFeatureSemanticsCode;
            return typeof code === 'number' && code === (code | 0) && code >= 0 && code <= 255 ? code : -1;
            """)
    private static native int semanticsCodeNative();

    @JSBody(script = """
            var scope = typeof globalThis !== 'undefined' ? globalThis : self;
            var config = scope.__gaiusWorldgenKernelConfig;
            return !!config && config.featuresEnabled === true && config.featuresVerify === true;
            """)
    private static native boolean verifyEnabledNative();

    @JSBody(script = """
            var scope = typeof globalThis !== 'undefined' ? globalThis : self;
            var config = scope.__gaiusWorldgenKernelConfig;
            return !!config && config.featuresEnabled === true && config.featuresVerify === true
                && config.featuresVerifySync !== true;
            """)
    private static native boolean verifyBackgroundNative();

    @JSBody(script = """
            var scope = typeof globalThis !== 'undefined' ? globalThis : self;
            var config = scope.__gaiusWorldgenKernelConfig;
            return !!config && config.featuresEnabled === true && config.featuresEagerInit !== true;
            """)
    private static native boolean deferUntilWorldEnteredNative();

    @JSBody(script = """
            var scope = typeof globalThis !== 'undefined' ? globalThis : self;
            var config = scope.__gaiusWorldgenKernelConfig;
            if (!config || config.featuresEnabled !== true || config.featuresEagerInit === true) return 0;
            var ticks = config.featuresDeferTicks;
            if (typeof ticks === 'number' && ticks === (ticks | 0) && ticks >= 0 && ticks <= 600) return ticks;
            return 20;
            """)
    private static native int deferTicksAfterPlayerJoinNative();

    @JSBody(script = """
            var scope = typeof globalThis !== 'undefined' ? globalThis : self;
            if (scope.__gaiusFeaturesPrewarm === true) return true;
            var config = scope.__gaiusWorldgenKernelConfig;
            return !!config && config.featuresEnabled === true;
            """)
    private static native boolean prewarmEnabledNative();

    @JSBody(params = "kind", script = """
            var scope = typeof globalThis !== 'undefined' ? globalThis : self;
            scope.__gaiusFeaturesReentrantCount = (Number(scope.__gaiusFeaturesReentrantCount) || 0) + 1;
            """)
    private static native void recordReentrantNative(String kind);

    @JSBody(script = """
            var scope = typeof globalThis !== 'undefined' ? globalThis : self;
            var mirror = scope.GaiusKernelMirror;
            return !!mirror && typeof mirror.enabled === 'function' && mirror.enabled('features') === true;
            """)
    private static native boolean mirrorApprovedNative();

    @JSBody(params = "statusJson", script = """
            var scope = typeof globalThis !== 'undefined' ? globalThis : self;
            var stats = scope.__gaiusWorldgenStats || (scope.__gaiusWorldgenStats = {});
            stats.features = JSON.parse(statusJson);
            """)
    private static native void publishStatusNative(String statusJson);

    @JSBody(params = {"featureGenerators", "dispatched", "installed", "declined", "verified",
            "verifyMismatches", "verifyDeclined", "reentrant", "sequenceUnavailableErrors",
            "untaggedDeclineErrors", "untaggedVerifyErrors", "lastDecline", "lastDeclineCount",
            "lastVerify", "lastVerifyCount"}, script = """
            var scope = typeof globalThis !== 'undefined' ? globalThis : self;
            var stats = scope.__gaiusWorldgenStats || (scope.__gaiusWorldgenStats = {});
            var f = stats.features;
            if (!f || typeof f !== 'object') {
                f = stats.features = {declinedByReason: {}, verifyDeclinedByReason: {}};
            }
            if (!f.declinedByReason || typeof f.declinedByReason !== 'object') f.declinedByReason = {};
            if (!f.verifyDeclinedByReason || typeof f.verifyDeclinedByReason !== 'object') f.verifyDeclinedByReason = {};
            f.featureGenerators = featureGenerators;
            f.dispatched = dispatched;
            f.installed = installed;
            f.declined = declined;
            f.verified = verified;
            f.verifyMismatches = verifyMismatches;
            f.verifyDeclined = verifyDeclined;
            f.reentrant = reentrant;
            f.sequenceUnavailableErrors = sequenceUnavailableErrors;
            f.untaggedDeclineErrors = untaggedDeclineErrors;
            f.untaggedVerifyErrors = untaggedVerifyErrors;
            f.errors = sequenceUnavailableErrors + untaggedDeclineErrors + untaggedVerifyErrors;
            f.lastDecline = lastDecline;
            if (lastDecline && lastDeclineCount > 0) f.declinedByReason[lastDecline] = lastDeclineCount;
            f.lastVerify = lastVerify;
            if (lastVerify && lastVerifyCount > 0) f.verifyDeclinedByReason[lastVerify] = lastVerifyCount;
            return true;
            """)
    private static native boolean publishCountersNative(double featureGenerators, double dispatched, double installed,
            double declined, double verified, double verifyMismatches, double verifyDeclined, double reentrant,
            double sequenceUnavailableErrors, double untaggedDeclineErrors, double untaggedVerifyErrors,
            String lastDecline, double lastDeclineCount, String lastVerify, double lastVerifyCount);

    @JSBody(params = {"key", "image", "limit"}, script = """
            var k = globalThis.GaiusWorldgenKernel;
            if (!k || typeof k.registerFeatures !== 'function' || !image
                || !(image.length > 0) || image.length > limit) return false;
            return k.registerFeatures(key, new Uint8Array(image.buffer, image.byteOffset, image.length).slice()) === true;
            """)
    private static native boolean registerNative(int key, Int8Array image, int limit);

    @JSBody(script = "return globalThis.__gaiusGenOffload === '1';")
    public static native boolean useWorkerHeightmapChecks();

    @JSBody(params = "key", script = """
            var k = globalThis.GaiusWorldgenKernel;
            return !!k && typeof k.featuresUsable === 'function' && k.featuresUsable(key) === true;
            """)
    private static native boolean usableNative(int key);

    @JSBody(params = {"key", "chunkX", "chunkZ", "snapshot", "mode", "inputLimit", "resultLimit", "done", "error"}, script = """
            var settled = false;
            function bad(message) {
                if (settled) return;
                settled = true;
                error(String(message || 'transient:features-bridge-failed'));
            }
            var k = globalThis.GaiusWorldgenKernel;
            if (!k || typeof k.submitFeatures !== 'function') {
                bad('transient:needs-vanilla:features kernel facade missing');
                return false;
            }
            if (!snapshot || !(snapshot.length > 0) || snapshot.length > inputLimit
                || mode < 0 || mode > 2 || mode !== (mode | 0)) {
                bad('transient:features-invalid-input');
                return false;
            }
            try {
                var input = new Uint8Array(snapshot.buffer, snapshot.byteOffset, snapshot.length).slice();
                k.submitFeatures(key, input, mode, function(result) {
                    if (settled) return;
                    var bytes;
                    try {
                        var tag = Object.prototype.toString.call(result);
                        if (tag === '[object Int8Array]') {
                            if (!(result.byteLength > 0) || result.byteLength > resultLimit) {
                                bad('transient:features-invalid-result');
                                return;
                            }
                            bytes = result;
                        } else if (tag === '[object ArrayBuffer]') {
                            if (!(result.byteLength > 0) || result.byteLength > resultLimit) {
                                bad('transient:features-invalid-result');
                                return;
                            }
                            bytes = new Int8Array(result);
                        } else {
                            bad('transient:features-invalid-result');
                            return;
                        }
                    } catch (ignored) { bad('transient:features-invalid-result'); return; }
                    settled = true;
                    done(bytes);
                }, bad, chunkX, chunkZ);
                return true;
            } catch (ignored) {
                bad('transient:features-bridge-failed');
                return false;
            }
            """)
    private static native boolean submitNative(int key, int chunkX, int chunkZ, Int8Array snapshot, int mode,
            int inputLimit, int resultLimit, ResultCallback done, ErrorCallback error);

    @JSBody(params = {"source", "target"}, script = "target.set(source);")
    private static native void copyNative(Int8Array source, Int8Array target);
}
