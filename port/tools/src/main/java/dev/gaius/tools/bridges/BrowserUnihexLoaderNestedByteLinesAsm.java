package dev.gaius.tools.bridges;

import java.io.IOException;
import java.util.jar.JarFile;
import org.objectweb.asm.Opcodes;

/** Builds the ByteLines browser record from the matching record in a local named client jar. */
public final class BrowserUnihexLoaderNestedByteLinesAsm implements Opcodes {
    private BrowserUnihexLoaderNestedByteLinesAsm() {}

    public static byte[] emit(JarFile jar) throws IOException {
        return BrowserUnihexLoaderNestedBrowserGlyphAsm.RecordBridge.lines(jar, "Byte", "[B", 238, false);
    }
}
