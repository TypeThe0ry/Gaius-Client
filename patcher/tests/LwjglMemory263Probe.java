package org.lwjgl.system;

import java.lang.reflect.Array;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.nio.*;
import java.util.Arrays;
import java.util.HexFormat;

/** Compiles against only the upstream ABI and the public browser memory API. */
public final class LwjglMemory263Probe {
    private static void check(boolean pass, String message) {
        if (!pass) throw new AssertionError(message);
    }

    private static void copies(MemoryBackend backend, long address) throws Exception {
        Object[] arrays = { new byte[]{0, -1, 42}, new char[]{0, '\u2014', 42},
                new short[]{0, -512, 42}, new int[]{0, 0x89012345, 42}, new long[]{0, 1L << 42, 42},
                new float[]{0, -1.25f, 42}, new double[]{0, Math.PI, 42} };
        int[] widths = {1, 2, 2, 4, 8, 4, 8};
        for (int i = 0; i < arrays.length; i++) {
            Object src = arrays[i];
            Class<?> type = src.getClass();
            Object dst = Array.newInstance(type.componentType(), 3);
            Method put = MemoryBackend.class.getMethod("memcpy", type, long.class, int.class, int.class);
            Method get = MemoryBackend.class.getMethod("memcpy", long.class, type, int.class, int.class);
            backend.memset(address, 0x55, 32);
            put.invoke(backend, src, address + 1, 1, 2);
            get.invoke(backend, address + 1, dst, 0, 2);
            check(Array.get(dst, 0).equals(Array.get(src, 1)) && Array.get(dst, 1).equals(Array.get(src, 2)), "offset " + type);
            check(backend.getByte(address) == 0x55 && backend.getByte(address + 1 + widths[i] * 2) == 0x55, "guard " + type);
            put.invoke(backend, src, 0L, 3, 0);
            get.invoke(backend, 0L, dst, 3, 0);
        }
        byte[] data = HexFormat.of().parseHex("00010203040506070809");
        check(backend.getLong(data, 1) == ByteBuffer.wrap(data).order(ByteOrder.nativeOrder()).getLong(1), "getLong");
        try { backend.getLong(data, 1L << 32); throw new AssertionError("offset truncation"); }
        catch (IndexOutOfBoundsException expected) { }
        backend.memset(address, 0x55, 32);
        try { backend.memcpy(new int[]{-1, -1}, address + 30, 0, 2); throw new AssertionError("short region"); }
        catch (IndexOutOfBoundsException expected) { }
        check(backend.getByte(address + 30) == 0x55, "partial int write");
        try { backend.memcpy(new short[2], address, 1, 2); throw new AssertionError("short array"); }
        catch (IndexOutOfBoundsException expected) { }
        check(backend.getByte(address) == 0x55, "partial array write");
    }

    private static void strings(MemoryBackend backend, long a) {
        backend.putBoolean(a, true);
        check(backend.getByte(a) == 1, "true");
        backend.putBoolean(a, false);
        check(backend.getByte(a) == 0, "false");
        for (CharSequence text : Arrays.asList("A\u00ff\u0142", new StringBuilder("A\u00ff\u0142"))) {
            if (text instanceof String s) backend.putStringASCII(s, true, a);
            else backend.putStringASCII(text, true, a);
            check(backend.getStringASCII(a, 3).equals("A\u00ffB") && backend.getByte(a + 3) == 0, "ASCII");
            if (text instanceof String s) backend.putStringUTF16(s, true, a);
            else backend.putStringUTF16(text, true, a);
            check(backend.getStringUTF16(a, 3).contentEquals(text) && backend.getShort(a + 6) == 0, "UTF16");
        }
        String[] inputs = {"", "A\u00a2", "\ud83d\ude80", "\ud800", "\udc00", "\ud800X"};
        String[] sequenceHex = {"", "41c2a2", "f09f9a80", null, "edb080", "f0829198"};
        for (int i = 0; i < inputs.length; i++) for (boolean nul : new boolean[]{false, true}) {
            String text = inputs[i];
            backend.memset(a, 0x55, 32);
            try {
                backend.putStringUTF8(new StringBuilder(text), nul, a);
                check(sequenceHex[i] != null, "expected unpaired high surrogate failure");
                byte[] encoded = HexFormat.of().parseHex(sequenceHex[i] + (nul ? "00" : ""));
                byte[] actual = new byte[encoded.length];
                backend.memcpy(a, actual, 0, actual.length);
                check(Arrays.equals(actual, encoded) && backend.getByte(a + actual.length) == 0x55, "UTF8 sequence");
            } catch (StringIndexOutOfBoundsException e) {
                check(sequenceHex[i] == null && backend.getByte(a) == 0x55, "partial sequence write");
            }
            byte[] utf8 = text.getBytes(java.nio.charset.StandardCharsets.UTF_8);
            int length = utf8.length + (nul ? 1 : 0);
            backend.memset(a, 0x55, 32);
            try { backend.putStringUTF8(text, nul, a, length - 1); throw new AssertionError("short limit"); }
            catch (BufferOverflowException expected) { }
            check(backend.getByte(a) == 0x55, "partial bounded write");
            check(backend.putStringUTF8(text, nul, a, length) == length, "bounded length");
            byte[] actual = new byte[length];
            backend.memcpy(a, actual, 0, length);
            check(Arrays.equals(actual, Arrays.copyOf(utf8, length)) && backend.getByte(a + length) == 0x55, "bounded data");
        }
        // Fail during the encoder pass after the length pass has already read both chars.
        CharSequence interrupted = new CharSequence() {
            int reads;
            public int length() { return 2; }
            public char charAt(int i) { if (++reads == 4) throw new IllegalArgumentException(); return 'A'; }
            public CharSequence subSequence(int i, int j) { throw new UnsupportedOperationException(); }
        };
        int live = BrowserMemory.liveRegions();
        backend.memset(a, 0x55, 32);
        try { backend.putStringUTF8(interrupted, true, a); throw new AssertionError("expected reader failure"); }
        catch (IllegalArgumentException expected) { }
        check(backend.getByte(a) == 0x55 && BrowserMemory.liveRegions() == live, "staged write cleanup");
        MemoryStack stack = MemoryStack.stackGet();
        try (MemoryStack frame = stack.push()) {
            long top = frame.getPointerAddress();
            ByteBuffer b = frame.UTF8("a\u00a2", true);
            check(b.position() == 0 && b.remaining() == 4 && b.get(3) == 0, "allocator view");
            check(MemoryUtil.memAddress(b) == frame.getPointerAddress() && frame.getPointerAddress() < top, "stack allocator");
            check(backend.getStringUTF8(MemoryUtil.memAddress(b), 3).equals("a\u00a2"), "allocator bytes");
        }
    }

    public static void main(String[] args) throws Exception {
        MemoryBackend backend = MemoryUtil.memBackend();
        Class<?> type = backend.getClass();
        check(type.getField("INSTANCE").get(null) == backend, "singleton");
        int methods = 0;
        for (Method method : MemoryBackend.class.getMethods()) if (Modifier.isAbstract(method.getModifiers())) {
            Method implementation = type.getDeclaredMethod(method.getName(), method.getParameterTypes());
            check(!Modifier.isAbstract(implementation.getModifiers()) && implementation.getReturnType() == method.getReturnType(), method.toString());
            methods++;
        }
        check(methods == 112, "abstract ABI count " + methods);
        for (ByteBuffer storage : Arrays.asList(ByteBuffer.allocate(32), ByteBuffer.allocateDirect(32))) {
            long address = BrowserMemory.register(storage);
            try { copies(backend, address); strings(backend, address); }
            finally { BrowserMemory.free(address); }
        }
        System.out.println("OK 112 concrete ABI methods, 14 array copies, heap/direct, strings and stack allocation");
    }
}
