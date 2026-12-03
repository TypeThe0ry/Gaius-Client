package dev.gaius.browser.kernel.worldgen;

/**
 * The seam of the FEATURES kernel handoff (WP10 prototype): bytes in, bytes out. A kernel receives one snapshot frame
 * (format {@code FSN1}, {@link FeaturesCodec263#encodeSnapshot}) and answers one diff frame ({@code FDF1}).
 * Anything that implements this interface plugs into {@link FeaturesHandoff263}:
 * the vanilla-Java {@link FeaturesFakeKernel263} (a second object graph on HotSpot), a process adapter that speaks the
 * two frames over a pipe to a native Rust binary, or a Wasm worker. The kernel must be a pure function of the snapshot:
 * no access to the real world, the level or any shared mutable state.
 *
 * <p>An implementation that cannot answer (unsupported feature, decode error, timeout) throws any exception;
 * the handoff then runs the Java suffix on the real region, which is exact by construction.
 */
public interface FeaturesKernel263 {
    /** Runs decoration steps 6..10 for the chunk of {@code snapshot} and returns the diff frame. */
    byte[] run(byte[] snapshot) throws Exception;

    /** Short name for logs. */
    default String name() {
        return getClass().getSimpleName();
    }
}
