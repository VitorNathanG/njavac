package preferred;

import java.util.ArrayList;
import java.util.List;

public class Named {
    public interface Typed<T> {
        String name(T item);

        List<String> names(T item);
    }

    public interface Plain {
        Object name(Object item);

        @SuppressWarnings("rawtypes")
        List names(Object item);
    }

    public interface Both<T> extends Typed<T>, Plain {}

    static class All implements Both<Object> {
        public String name(Object item) {
            return "name";
        }

        public List<String> names(Object item) {
            return new ArrayList<String>(List.of("name"));
        }
    }

    public static Both<? super Object> of() {
        return new All();
    }
}
