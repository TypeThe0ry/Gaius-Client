package dev.gaius.tools.bridges;

import java.io.IOException;
import java.util.jar.JarFile;
import org.objectweb.asm.Opcodes;

/** Builds the IntLines browser record from the matching record in a local named client jar. */
public final class BrowserUnihexLoaderNestedIntLinesAsm implements Opcodes {
    private BrowserUnihexLoaderNestedIntLinesAsm() {}

    public static byte[] emit(JarFile jar) throws IOException {
        return BrowserUnihexLoaderNestedBrowserGlyphAsm.RecordBridge.lines(jar, "Int", "[I", 262, true);
    }
}
