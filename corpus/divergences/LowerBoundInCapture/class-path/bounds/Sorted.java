package bounds;

import java.util.function.Supplier;

public class Sorted<T extends Comparable<T>> {
    public void take(Supplier<T> supplier) {
        System.out.println("Supplier");
    }

    public void take(Object object) {
        System.out.println("Object");
    }
}
