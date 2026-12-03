package dev.gaius.browser.kernel.worldgen;

import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.Arrays;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

/**
 * Process adapter of the kernel seam (JVM only, WP10 prototype): speaks the two handoff frames over a pipe to a native binary
 * (the future Rust kernel built as a command line tool, or any script). Framing on both pipes: {@code u32 length (little
 * endian)} then the frame; a reply of length 0 means "declined" (the Java suffix runs). The child is started once and kept;
 * a dead child, a short read or a reply later than {@code timeoutMs} raises an exception and so a Java fallback of that job.
 *
 * <p>Select with {@code -Dgaius.features.kernel=exec:<command and arguments>} (split on spaces).
 */
public final class FeaturesExecKernel263 implements FeaturesKernel263 {
    private final String[] command;
    private final long timeoutMs;
    private Process process;
    private OutputStream toChild;
    private InputStream fromChild;

    public FeaturesExecKernel263(String commandLine, long timeoutMs) {
        this.command = commandLine.trim().split("\\s+");
        this.timeoutMs = timeoutMs;
    }

    @Override
    public String name() {
        return "exec:" + String.join(" ", command);
    }

    private void ensure() throws IOException {
        if (process == null || !process.isAlive()) {
            process = new ProcessBuilder(command).redirectError(ProcessBuilder.Redirect.INHERIT).start();
            toChild = new BufferedOutputStream(process.getOutputStream(), 1 << 16);
            fromChild = new BufferedInputStream(process.getInputStream(), 1 << 16);
        }
    }

    private static void le32(OutputStream out, int v) throws IOException {
        out.write(v);
        out.write(v >>> 8);
        out.write(v >>> 16);
        out.write(v >>> 24);
    }

    private static int readFully(InputStream in, byte[] buf, int len) throws IOException {
        int got = 0;
        while (got < len) {
            int n = in.read(buf, got, len - got);
            if (n < 0) {
                throw new IOException("kernel closed the pipe after " + got + " of " + len + " bytes");
            }
            got += n;
        }
        return got;
    }

    @Override
    public byte[] run(byte[] snapshot) throws Exception {
        ensure();
        le32(toChild, snapshot.length);
        toChild.write(snapshot);
        toChild.flush();
        long deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(timeoutMs);
        while (fromChild.available() < 4) {
            if (!process.isAlive() && fromChild.available() < 4) {
                throw new IOException("kernel process exited");
            }
            if (System.nanoTime() > deadline) {
                process.destroyForcibly();
                throw new TimeoutException("kernel did not answer in " + timeoutMs + " ms");
            }
            Thread.sleep(0, 200_000);
        }
        byte[] head = new byte[4];
        readFully(fromChild, head, 4);
        int len = (head[0] & 0xff) | (head[1] & 0xff) << 8 | (head[2] & 0xff) << 16 | (head[3] & 0xff) << 24;
        if (len == 0) {
            throw new IllegalStateException("kernel declined the job");
        }
        byte[] reply = new byte[len];
        readFully(fromChild, reply, len);
        return Arrays.copyOf(reply, len);
    }
}
