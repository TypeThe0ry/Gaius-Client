import com.mojang.logging.LogUtils;
import java.io.*;
import java.lang.reflect.Modifier;
import java.util.*;
import java.util.concurrent.atomic.AtomicInteger;
import org.slf4j.*;
import org.slf4j.event.Level;
import org.slf4j.helpers.*;
import org.slf4j.spi.*;

/** An SLF4J provider which records the name requested, without desktop Log4j or TeaVM. */
public final class BrowserLogUtilsProbe implements SLF4JServiceProvider {
    private static final List<String> lookups = new ArrayList<>();
    public ILoggerFactory getLoggerFactory() { return name -> { lookups.add(name); return NOPLogger.NOP_LOGGER; }; }
    public IMarkerFactory getMarkerFactory() { return new BasicMarkerFactory(); }
    public MDCAdapter getMDCAdapter() { return new NOPMDCAdapter(); }
    public String getRequestedApiVersion() { return "2.0.99"; }
    public void initialize() {}

    private static void shape(Class<?> type) {
        var members = new TreeSet<String>();
        for (var m : type.getDeclaredMethods()) members.add(m.toGenericString());
        for (var f : type.getDeclaredFields()) members.add(f.toGenericString());
        for (var c : type.getDeclaredConstructors()) members.add(c.toGenericString());
        System.out.println(type.toGenericString() + " nest=" + type.getNestHost().getName() + " members=" + members);
    }

    private static void expect(Class<? extends Throwable> type, Runnable action) {
        try { action.run(); } catch (Throwable actual) {
            if (actual.getClass() == type) return;
            throw new AssertionError(actual);
        }
        throw new AssertionError("expected " + type.getName());
    }

    public static void main(String[] args) throws Exception {
        if (!BrowserLogUtilsProbe.class.desiredAssertionStatus()) throw new AssertionError("need -ea");
        System.setProperty("slf4j.provider", BrowserLogUtilsProbe.class.getName());
        assert LogUtils.isLoggerActive();
        for (var level : Level.values()) LogUtils.configureRootLoggingLevel(level);
        LogUtils.configureRootLoggingLevel(null);
        assert lookups.isEmpty();
        assert LogUtils.getLogger() == NOPLogger.NOP_LOGGER;
        assert LogUtils.getLogger() == NOPLogger.NOP_LOGGER;
        assert lookups.equals(List.of("Minecraft", "Minecraft")) : lookups;
        var count = new AtomicInteger();
        Object token = new Object();
        Object result = LogUtils.defer(() -> { count.incrementAndGet(); return token; });
        assert count.get() == 1 && result == token;
        assert LogUtils.defer(() -> null) == null;
        expect(NullPointerException.class, () -> LogUtils.defer(null));
        var sentinel = new IllegalStateException();
        try { LogUtils.defer(() -> { throw sentinel; }); throw new AssertionError(); }
        catch (IllegalStateException actual) { assert actual == sentinel; }

        Marker fatal = LogUtils.FATAL_MARKER;
        assert fatal == LogUtils.FATAL_MARKER && LogUtils.FATAL_MARKER_ID.equals("FATAL");
        assert fatal.getName().equals("FATAL") && fatal.toString().equals("FATAL");
        Class<?> marker = fatal.getClass();
        assert marker.getName().equals(LogUtils.class.getName() + "$GaiusMarker");
        assert marker.getModifiers() == (Modifier.PRIVATE | Modifier.STATIC | Modifier.FINAL);
        assert marker.getNestHost() == LogUtils.class;
        assert ObjectStreamClass.lookup(marker).getSerialVersionUID() == 1L;
        var constructor = marker.getDeclaredConstructor(String.class);
        constructor.setAccessible(true);
        Marker second = (Marker) constructor.newInstance("FATAL");
        Marker empty = (Marker) constructor.newInstance((Object) null);
        var factory = new BasicMarkerFactory();
        Marker peer = factory.getMarker("FATAL"), other = factory.getMarker("child");
        for (Marker m : List.of(fatal, second, peer)) {
            assert fatal.equals(m) && fatal.contains(m) && fatal.hashCode() == m.hashCode();
        }
        peer.add(other);
        for (Marker m : Arrays.asList(null, fatal, other)) { fatal.add(m); assert !fatal.remove(m); }
        assert !fatal.hasChildren() && !fatal.hasReferences() && !fatal.iterator().hasNext();
        expect(NoSuchElementException.class, () -> fatal.iterator().next());
        assert fatal.contains("FATAL") && !fatal.contains("fatal") && !fatal.contains(other);
        assert !fatal.contains((Marker) null) && !fatal.contains((String) null);
        assert !fatal.equals("FATAL") && !fatal.equals(null) && !fatal.equals(empty);
        assert empty.equals(empty) && empty.contains(empty) && empty.toString() == null;
        expect(NullPointerException.class, empty::hashCode);
        expect(NullPointerException.class, () -> empty.contains("FATAL"));
        var bytes = new ByteArrayOutputStream();
        try (var os = new ObjectOutputStream(bytes)) { os.writeObject(fatal); }
        try (var is = new ObjectInputStream(new ByteArrayInputStream(bytes.toByteArray()))) {
            assert fatal.equals(is.readObject());
        }
        shape(LogUtils.class);
        shape(marker);
        System.out.println("OK: logger/defer/marker/serialization");
    }
}
