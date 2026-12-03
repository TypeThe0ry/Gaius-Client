import com.google.gson.internal.UnsafeAllocator;
import com.google.gson.internal.sql.SqlTypesSupport;

/** Compile against stock Gson so even the SUPPORTS_SQL_TYPES field is read at runtime. */
public final class Gson263Probe {
    static final class WithConstructor {
        final int marker;
        private WithConstructor() { marker = 26; }
    }

    static final class WithoutDefault {
        WithoutDefault(int value) {}
    }

    public static void main(String[] args) throws Exception {
        System.out.println("sql=" + SqlTypesSupport.SUPPORTS_SQL_TYPES
                + " factories=" + SqlTypesSupport.SQL_TYPE_FACTORIES.size());
        if (!SqlTypesSupport.SUPPORTS_SQL_TYPES && (SqlTypesSupport.DATE_DATE_TYPE != null
                || SqlTypesSupport.TIMESTAMP_DATE_TYPE != null || SqlTypesSupport.DATE_FACTORY != null
                || SqlTypesSupport.TIME_FACTORY != null || SqlTypesSupport.TIMESTAMP_FACTORY != null)) {
            throw new AssertionError("SQL adapter remains registered");
        }
        UnsafeAllocator allocator = UnsafeAllocator.INSTANCE;
        System.out.println("constructor=" + allocator.newInstance(WithConstructor.class).marker);
        try {
            allocator.newInstance(WithoutDefault.class);
            System.out.println("missing-constructor=allocated");
        } catch (NoSuchMethodException expected) {
            System.out.println("missing-constructor=rejected");
        }
    }
}
