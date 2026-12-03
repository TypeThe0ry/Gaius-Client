import java.io.File;
import org.teavm.diagnostics.DefaultProblemTextConsumer;
import org.teavm.tooling.TeaVMTargetType;
import org.teavm.tooling.TeaVMTool;
import org.teavm.vm.TeaVMOptimizationLevel;

/** Run the same small program through the locked compiler with either Gson classpath. */
public final class Gson263WasmLink {
    public static void main(String[] args) throws Exception {
        TeaVMTool tool = new TeaVMTool();
        tool.setClassLoader(Gson263WasmLink.class.getClassLoader());
        // An explicit bytecode path prevents the host JDK from satisfying missing target classes.
        tool.setClassPath(java.util.Arrays.stream(System.getProperty("java.class.path").split(File.pathSeparator))
                .map(File::new).toList());
        tool.setMainClass("Gson263Probe");
        tool.setTargetType(TeaVMTargetType.WEBASSEMBLY_GC);
        tool.setOptimizationLevel(TeaVMOptimizationLevel.ADVANCED);
        tool.setTargetDirectory(new File(args[0]));
        tool.setTargetFileName("probe.wasm");
        tool.generate();
        for (var problem : tool.getProblemProvider().getSevereProblems()) {
            var text = new DefaultProblemTextConsumer();
            problem.render(text);
            System.out.println(text.getText());
        }
        if (!tool.getProblemProvider().getSevereProblems().isEmpty()) {
            System.exit(1);
        }
        System.out.println("WasmGC link OK");
    }
}
