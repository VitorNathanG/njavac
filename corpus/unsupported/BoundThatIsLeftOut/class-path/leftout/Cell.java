package leftout;

import java.util.List;

public interface Cell<T> {
    default List<T> of(T value) {
        return List.of();
    }
}
