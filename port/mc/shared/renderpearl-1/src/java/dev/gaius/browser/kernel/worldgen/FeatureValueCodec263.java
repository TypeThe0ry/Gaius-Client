package dev.gaius.browser.kernel.worldgen;

import com.mojang.datafixers.util.Pair;
import com.mojang.serialization.DataResult;
import com.mojang.serialization.DynamicOps;
import com.mojang.serialization.MapLike;
import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.stream.Stream;

/**
 * Canonical value-tree operations and wire writer for the FEATURES IR.
 *
 * <p>Wire values are tagged and little-endian: {@code 0 NULL}, {@code 1 FALSE}, {@code 2 TRUE},
 * {@code 3 I32}, {@code 4 I64}, {@code 5 F32}, {@code 6 F64}, {@code 7 STR} (a {@code u32}
 * string-table index), {@code 8 LIST} (a {@code u32} count and values), and {@code 9 MAP} (a
 * {@code u32} count followed by string-table key indices and values). Strings in {@code STRS} are
 * unique and sorted by their UTF-8 bytes; map entries use the same order. Each string-table row
 * is {@code u32 byte_length, UTF-8 bytes}. The standalone {@code GVAL} fixture has a 4-byte
 * magic, {@code u16 version=1}, {@code u16 reserved=0}, the string table, then one value.
 *
 * <p>{@link #ops()} can be wrapped in a live {@code RegistryOps} before calling a vanilla codec.
 * Values are immutable and keep the original numeric width, including the distinction between
 * {@code float} and {@code double}. No registry lookup, reflection, or mutable global state is
 * performed here.
 */
public final class FeatureValueCodec263 {
    private static final int GVAL_MAGIC = 0x4c415647; // "GVAL" in little-endian byte order.
    private static final int VERSION = 1;
    private static final int MAX_DEPTH = 64;
    private static final int MAX_ITEMS = 1 << 20;

    private static final DynamicOps<Value> OPS = new ValueOps();

    private FeatureValueCodec263() {
    }

    /** Returns the DynamicOps used to make vanilla codecs produce immutable value trees. */
    public static DynamicOps<Value> ops() {
        return OPS;
    }

    /** Extracts a codec result or reports its serialization error with context. */
    public static Value require(DataResult<Value> result) {
        return Objects.requireNonNull(result, "result").getOrThrow(message -> new IllegalArgumentException("feature value: " + message));
    }

    /** Immutable scalar/list/map value retained by codec encoding and the IR writer. */
    public static final class Value {
        public enum Kind {
            NULL,
            BOOL,
            I32,
            I64,
            F32,
            F64,
            STRING,
            LIST,
            MAP
        }

        private static final Value NULL = new Value(Kind.NULL, null);
        private final Kind kind;
        private final Object value;

        private Value(Kind kind, Object value) {
            this.kind = kind;
            this.value = value;
        }

        public static Value nullValue() {
            return NULL;
        }

        public static Value bool(boolean value) {
            return new Value(Kind.BOOL, value);
        }

        public static Value i32(int value) {
            return new Value(Kind.I32, value);
        }

        public static Value i64(long value) {
            return new Value(Kind.I64, value);
        }

        public static Value f32(float value) {
            return new Value(Kind.F32, value);
        }

        public static Value f64(double value) {
            return new Value(Kind.F64, value);
        }

        public static Value string(String value) {
            return new Value(Kind.STRING, Objects.requireNonNull(value, "value"));
        }

        public static Value list(List<Value> values) {
            return new Value(Kind.LIST, Collections.unmodifiableList(new ArrayList<>(values)));
        }

        public static Value map(Map<String, Value> values) {
            TreeMap<String, Value> sorted = new TreeMap<>(UTF8_ORDER);
            for (Map.Entry<String, Value> entry : values.entrySet()) {
                String key = Objects.requireNonNull(entry.getKey(), "map key");
                if (sorted.put(key, Objects.requireNonNull(entry.getValue(), "map value")) != null) {
                    throw new IllegalArgumentException("duplicate map key: " + key);
                }
            }
            return new Value(Kind.MAP, Collections.unmodifiableMap(sorted));
        }

        public Kind kind() {
            return kind;
        }

        public boolean booleanValue() {
            return (Boolean) value;
        }

        public int intValue() {
            return (Integer) value;
        }

        public long longValue() {
            return (Long) value;
        }

        public float floatValue() {
            return (Float) value;
        }

        public double doubleValue() {
            return (Double) value;
        }

        public String stringValue() {
            return (String) value;
        }

        @SuppressWarnings("unchecked")
        public List<Value> listValue() {
            return (List<Value>) value;
        }

        @SuppressWarnings("unchecked")
        public Map<String, Value> mapValue() {
            return (Map<String, Value>) value;
        }

        @Override
        public boolean equals(Object other) {
            if (!(other instanceof Value)) {
                return false;
            }
            Value that = (Value) other;
            if (kind != that.kind) {
                return false;
            }
            if (kind == Kind.F32) {
                return Float.floatToRawIntBits(floatValue()) == Float.floatToRawIntBits(that.floatValue());
            }
            if (kind == Kind.F64) {
                return Double.doubleToRawLongBits(doubleValue()) == Double.doubleToRawLongBits(that.doubleValue());
            }
            return Objects.equals(value, that.value);
        }

        @Override
        public int hashCode() {
            if (kind == Kind.F32) {
                return 31 * kind.hashCode() + Float.floatToRawIntBits(floatValue());
            }
            if (kind == Kind.F64) {
                long bits = Double.doubleToRawLongBits(doubleValue());
                return 31 * kind.hashCode() + (int) (bits ^ (bits >>> 32));
            }
            return 31 * kind.hashCode() + Objects.hashCode(value);
        }

        private Number numberValue() {
            switch (kind) {
                case I32:
                    return intValue();
                case I64:
                    return longValue();
                case F32:
                    return floatValue();
                case F64:
                    return doubleValue();
                default:
                    throw new IllegalStateException("not numeric: " + kind);
            }
        }

        @Override
        public String toString() {
            return "Value{" + kind + ", " + value + "}";
        }
    }

    /** Sorted, unique string table shared by all values in one image. */
    public static final class StringTable {
        private final TreeSet<String> values = new TreeSet<>(UTF8_ORDER);
        private Map<String, Integer> indices;

        public void add(String value) {
            if (value == null) {
                throw new NullPointerException("string table value");
            }
            if (indices != null) {
                throw new IllegalStateException("string table is already frozen");
            }
            values.add(value);
        }

        public List<String> values() {
            return Collections.unmodifiableList(new ArrayList<>(values));
        }

        public int index(String value) {
            if (!values.contains(value)) {
                throw new IllegalArgumentException("string is not in the table: " + value);
            }
            if (indices == null) {
                TreeMap<String, Integer> built = new TreeMap<>(UTF8_ORDER);
                int i = 0;
                for (String string : values) {
                    built.put(string, i++);
                }
                indices = built;
            }
            return indices.get(value);
        }

        public void writeTo(Writer writer) {
            writer.u32(values.size());
            for (String value : values) {
                byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
                writer.u32(bytes.length);
                writer.bytes(bytes);
            }
        }
    }

    /** Bounded little-endian byte writer used by GFIR sections. */
    public static final class Writer {
        private final ByteArrayOutputStream out = new ByteArrayOutputStream();

        public void u8(int value) {
            out.write(value & 0xff);
        }

        public void u16(int value) {
            u8(value);
            u8(value >>> 8);
        }

        public void u32(int value) {
            u8(value);
            u8(value >>> 8);
            u8(value >>> 16);
            u8(value >>> 24);
        }

        public void i32(int value) {
            u32(value);
        }

        public void i64(long value) {
            u32((int) value);
            u32((int) (value >>> 32));
        }

        public void f32(float value) {
            i32(Float.floatToRawIntBits(value));
        }

        public void f64(double value) {
            i64(Double.doubleToRawLongBits(value));
        }

        public void bytes(byte[] value) {
            out.write(value, 0, value.length);
        }

        public int size() {
            return out.size();
        }

        public byte[] toByteArray() {
            return out.toByteArray();
        }
    }

    /** Adds every string key and scalar string below {@code root} to {@code strings}. */
    public static void collectStrings(Value root, StringTable strings) {
        collectStrings(root, strings, 0, new int[] {0});
    }

    private static void collectStrings(Value value, StringTable strings, int depth, int[] items) {
        checkBudget(depth, items);
        switch (value.kind()) {
            case STRING:
                strings.add(value.stringValue());
                break;
            case LIST:
                for (Value child : value.listValue()) {
                    collectStrings(child, strings, depth + 1, items);
                }
                break;
            case MAP:
                for (Map.Entry<String, Value> entry : value.mapValue().entrySet()) {
                    strings.add(entry.getKey());
                    collectStrings(entry.getValue(), strings, depth + 1, items);
                }
                break;
            default:
                break;
        }
    }

    /** Writes one value using a previously collected string table. */
    public static void writeValue(Writer writer, Value root, StringTable strings) {
        writeValue(writer, root, strings, 0, new int[] {0});
    }

    private static void writeValue(Writer writer, Value value, StringTable strings, int depth, int[] items) {
        checkBudget(depth, items);
        switch (value.kind()) {
            case NULL:
                writer.u8(0);
                break;
            case BOOL:
                writer.u8(value.booleanValue() ? 2 : 1);
                break;
            case I32:
                writer.u8(3);
                writer.i32(value.intValue());
                break;
            case I64:
                writer.u8(4);
                writer.i64(value.longValue());
                break;
            case F32:
                writer.u8(5);
                writer.f32(value.floatValue());
                break;
            case F64:
                writer.u8(6);
                writer.f64(value.doubleValue());
                break;
            case STRING:
                writer.u8(7);
                writer.u32(strings.index(value.stringValue()));
                break;
            case LIST:
                writer.u8(8);
                writer.u32(value.listValue().size());
                for (Value child : value.listValue()) {
                    writeValue(writer, child, strings, depth + 1, items);
                }
                break;
            case MAP:
                writer.u8(9);
                writer.u32(value.mapValue().size());
                for (Map.Entry<String, Value> entry : value.mapValue().entrySet()) {
                    writer.u32(strings.index(entry.getKey()));
                    writeValue(writer, entry.getValue(), strings, depth + 1, items);
                }
                break;
            default:
                throw new IllegalStateException("unsupported value kind " + value.kind());
        }
    }

    /** Encodes a standalone {@code GVAL} fixture with its own canonical string table. */
    public static byte[] encodeGval(Value root) {
        StringTable strings = new StringTable();
        collectStrings(root, strings);
        Writer writer = new Writer();
        writer.u32(GVAL_MAGIC);
        writer.u16(VERSION);
        writer.u16(0);
        strings.writeTo(writer);
        writeValue(writer, root, strings);
        return writer.toByteArray();
    }

    /** Returns a canonical JSON representation for reports and golden diagnostics. */
    public static String toJson(Value value) {
        StringBuilder out = new StringBuilder();
        appendJson(out, value, 0, new int[] {0});
        return out.toString();
    }

    private static void appendJson(StringBuilder out, Value value, int depth, int[] items) {
        checkBudget(depth, items);
        switch (value.kind()) {
            case NULL:
                out.append("null");
                break;
            case BOOL:
                out.append(value.booleanValue() ? "true" : "false");
                break;
            case I32:
                out.append(value.intValue());
                break;
            case I64:
                out.append(value.longValue());
                break;
            case F32:
                out.append(Float.toString(value.floatValue()));
                break;
            case F64:
                out.append(Double.toString(value.doubleValue()));
                break;
            case STRING:
                appendQuoted(out, value.stringValue());
                break;
            case LIST:
                out.append('[');
                boolean first = true;
                for (Value child : value.listValue()) {
                    if (!first) {
                        out.append(',');
                    }
                    first = false;
                    appendJson(out, child, depth + 1, items);
                }
                out.append(']');
                break;
            case MAP:
                out.append('{');
                first = true;
                for (Map.Entry<String, Value> entry : value.mapValue().entrySet()) {
                    if (!first) {
                        out.append(',');
                    }
                    first = false;
                    appendQuoted(out, entry.getKey());
                    out.append(':');
                    appendJson(out, entry.getValue(), depth + 1, items);
                }
                out.append('}');
                break;
            default:
                throw new IllegalStateException("unsupported value kind " + value.kind());
        }
    }

    private static void appendQuoted(StringBuilder out, String text) {
        out.append('"');
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            switch (c) {
                case '"':
                    out.append("\\\"");
                    break;
                case '\\':
                    out.append("\\\\");
                    break;
                case '\b':
                    out.append("\\b");
                    break;
                case '\f':
                    out.append("\\f");
                    break;
                case '\n':
                    out.append("\\n");
                    break;
                case '\r':
                    out.append("\\r");
                    break;
                case '\t':
                    out.append("\\t");
                    break;
                default:
                    if (c < 0x20) {
                        out.append("\\u00");
                        out.append(HEX[(c >>> 4) & 0xf]);
                        out.append(HEX[c & 0xf]);
                    } else {
                        out.append(c);
                    }
                    break;
            }
        }
        out.append('"');
    }

    private static final char[] HEX = "0123456789abcdef".toCharArray();

    private static void checkBudget(int depth, int[] items) {
        if (depth > MAX_DEPTH) {
            throw new IllegalArgumentException("feature value exceeds depth limit " + MAX_DEPTH);
        }
        if (++items[0] > MAX_ITEMS) {
            throw new IllegalArgumentException("feature value exceeds item limit " + MAX_ITEMS);
        }
    }

    private static final java.util.Comparator<String> UTF8_ORDER = (left, right) -> {
        byte[] a = left.getBytes(StandardCharsets.UTF_8);
        byte[] b = right.getBytes(StandardCharsets.UTF_8);
        int n = Math.min(a.length, b.length);
        for (int i = 0; i < n; i++) {
            int difference = (a[i] & 0xff) - (b[i] & 0xff);
            if (difference != 0) {
                return difference;
            }
        }
        return Integer.compare(a.length, b.length);
    };

    private static final class ValueOps implements DynamicOps<Value> {
        private static final java.util.Set<String> EMPTY_LIST_FIELDS = java.util.Set.of(
                "placement", "decorators", "log_decorators", "stump_decorators");

        @Override
        public Value empty() {
            return Value.nullValue();
        }

        @Override
        public Value emptyMap() {
            return Value.map(Collections.emptyMap());
        }

        @Override
        public Value emptyList() {
            return Value.list(Collections.emptyList());
        }

        @Override
        public <U> U convertTo(DynamicOps<U> outOps, Value input) {
            switch (input.kind()) {
                case NULL:
                    return outOps.empty();
                case BOOL:
                    return outOps.createBoolean(input.booleanValue());
                case I32:
                    return outOps.createInt(input.intValue());
                case I64:
                    return outOps.createLong(input.longValue());
                case F32:
                    return outOps.createFloat(input.floatValue());
                case F64:
                    return outOps.createDouble(input.doubleValue());
                case STRING:
                    return outOps.createString(input.stringValue());
                case LIST:
                    return outOps.createList(input.listValue().stream().map(v -> convertTo(outOps, v)));
                case MAP:
                    return outOps.createMap(input.mapValue().entrySet().stream()
                            .map(entry -> Pair.of(outOps.createString(entry.getKey()), convertTo(outOps, entry.getValue()))));
                default:
                    throw new IllegalStateException("unsupported value kind " + input.kind());
            }
        }

        @Override
        public DataResult<Number> getNumberValue(Value input) {
            if (input.kind() == Value.Kind.I32 || input.kind() == Value.Kind.I64 || input.kind() == Value.Kind.F32 || input.kind() == Value.Kind.F64) {
                return DataResult.success(input.numberValue());
            }
            return DataResult.error(() -> "not a number: " + input.kind());
        }

        @Override
        public Value createNumeric(Number value) {
            Objects.requireNonNull(value, "value");
            if (value instanceof Byte || value instanceof Short || value instanceof Integer) {
                return Value.i32(value.intValue());
            }
            if (value instanceof Long) {
                return Value.i64(value.longValue());
            }
            if (value instanceof Float) {
                return Value.f32(value.floatValue());
            }
            if (value instanceof Double) {
                return Value.f64(value.doubleValue());
            }
            throw new IllegalArgumentException("unsupported numeric representation: " + value.getClass().getName());
        }

        @Override
        public DataResult<Boolean> getBooleanValue(Value input) {
            if (input.kind() == Value.Kind.BOOL) {
                return DataResult.success(input.booleanValue());
            }
            return DataResult.error(() -> "not a boolean: " + input.kind());
        }

        @Override
        public Value createBoolean(boolean value) {
            return Value.bool(value);
        }

        @Override
        public DataResult<String> getStringValue(Value input) {
            if (input.kind() == Value.Kind.STRING) {
                return DataResult.success(input.stringValue());
            }
            return DataResult.error(() -> "not a string: " + input.kind());
        }

        @Override
        public Value createString(String value) {
            return Value.string(value);
        }

        @Override
        public DataResult<Value> mergeToList(Value prefix, Value value) {
            ArrayList<Value> list = new ArrayList<>();
            if (prefix.kind() == Value.Kind.LIST) {
                list.addAll(prefix.listValue());
            } else if (prefix.kind() != Value.Kind.NULL) {
                return DataResult.error(() -> "cannot append a list value to " + prefix.kind());
            }
            list.add(value);
            return DataResult.success(Value.list(list));
        }

        @Override
        public DataResult<Value> mergeToMap(Value prefix, Value key, Value value) {
            if (prefix.kind() != Value.Kind.MAP && prefix.kind() != Value.Kind.NULL) {
                return DataResult.error(() -> "cannot merge a map value into " + prefix.kind());
            }
            if (key.kind() != Value.Kind.STRING) {
                return DataResult.error(() -> "map key is not a string: " + key.kind());
            }
            if (value.kind() == Value.Kind.NULL && EMPTY_LIST_FIELDS.contains(key.stringValue())) {
                value = Value.list(Collections.emptyList());
            }
            TreeMap<String, Value> map = new TreeMap<>(UTF8_ORDER);
            if (prefix.kind() == Value.Kind.MAP) {
                map.putAll(prefix.mapValue());
            }
            map.put(key.stringValue(), value);
            return DataResult.success(Value.map(map));
        }

        @Override
        public DataResult<Stream<Pair<Value, Value>>> getMapValues(Value input) {
            if (input.kind() != Value.Kind.MAP) {
                return DataResult.error(() -> "not a map: " + input.kind());
            }
            return DataResult.success(input.mapValue().entrySet().stream()
                    // Codecs use ops.empty() for absent optional fields. Keep NULL in the exported
                    // tree, but expose it as absent while parsing. A PlacedFeature's modifier list
                    // and several feature configuration lists are represented by empty() inside
                    // codecs, so normalize those fields to equivalent empty lists before decoding.
                    .filter(entry -> entry.getValue().kind() != Value.Kind.NULL
                            || EMPTY_LIST_FIELDS.contains(entry.getKey()))
                    .map(entry -> Pair.of(Value.string(entry.getKey()),
                            entry.getValue().kind() == Value.Kind.NULL
                                    ? Value.list(Collections.emptyList()) : entry.getValue())));
        }

        @Override
        public Value createMap(Stream<Pair<Value, Value>> entries) {
            TreeMap<String, Value> map = new TreeMap<>(UTF8_ORDER);
            entries.forEach(pair -> {
                Value key = pair.getFirst();
                if (key.kind() != Value.Kind.STRING) {
                    throw new IllegalArgumentException("map key is not a string: " + key.kind());
                }
                String name = key.stringValue();
                if (map.put(name, pair.getSecond()) != null) {
                    throw new IllegalArgumentException("duplicate map key: " + name);
                }
            });
            return Value.map(map);
        }

        @Override
        public DataResult<Stream<Value>> getStream(Value input) {
            if (input.kind() != Value.Kind.LIST) {
                return DataResult.error(() -> "not a list: " + input.kind());
            }
            return DataResult.success(input.listValue().stream());
        }

        @Override
        public Value createList(Stream<Value> values) {
            ArrayList<Value> result = new ArrayList<>();
            values.forEach(result::add);
            return Value.list(result);
        }

        @Override
        public Value remove(Value input, String key) {
            if (input.kind() != Value.Kind.MAP || !input.mapValue().containsKey(key)) {
                return input;
            }
            TreeMap<String, Value> map = new TreeMap<>(UTF8_ORDER);
            map.putAll(input.mapValue());
            map.remove(key);
            return Value.map(map);
        }
    }
}
