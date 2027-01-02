package sources;

import java.util.List;

public interface Source<T> {
    T next();

    void push(T value);

    List<T> all(List<? extends T> more);

    default String describe(List<T> values) {
        return "source " + values.size();
    }
}
