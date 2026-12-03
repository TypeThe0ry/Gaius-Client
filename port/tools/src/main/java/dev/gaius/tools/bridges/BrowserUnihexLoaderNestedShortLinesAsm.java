package dev.gaius.tools.bridges;

import java.io.IOException;
import java.util.jar.JarFile;
import org.objectweb.asm.Opcodes;

/** Builds the ShortLines browser record from the matching record in a local named client jar. */
public final class BrowserUnihexLoaderNestedShortLinesAsm implements Opcodes {
    private BrowserUnihexLoaderNestedShortLinesAsm() {}

    public static byte[] emit(JarFile jar) throws IOException {
        return BrowserUnihexLoaderNestedBrowserGlyphAsm.RecordBridge.lines(jar, "Short", "[S", 250, false);
    }
}
