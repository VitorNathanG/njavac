package nested;

import java.util.List;

public interface Foo<T> extends Bar<List<T>> {
    static Foo<?> any() {
        return new TextFoo();
    }
}
