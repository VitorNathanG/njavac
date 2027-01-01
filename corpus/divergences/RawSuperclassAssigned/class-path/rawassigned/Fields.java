package rawassigned;

import java.util.ArrayList;
import java.util.List;

/** A class with a raw superclass, and a field with type arguments. */
@SuppressWarnings("rawtypes")
public class Fields {
    public static class Mid<T> extends ArrayList { }

    public List<?> values;

    public static Mid<Integer> mid() {
        return new Mid<>();
    }
}
