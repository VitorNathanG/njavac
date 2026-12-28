package bounds;

import java.util.List;

public class Lists<A, B extends List<A>> {
    public void take(List<A> list) {
        System.out.println("List");
    }

    public void take(Object object) {
        System.out.println("Object");
    }

    public void run(Runnable task) {
        System.out.println("Runnable");
    }

    public void run(Object task) {
        System.out.println("Object");
    }

    public Lists<A, B> self() {
        return this;
    }

    public static void pair(Lists<?, ?> lists, List<?> list) {
        System.out.println("List");
    }

    public static void pair(Lists<?, ?> lists, Object object) {
        System.out.println("Object");
    }
}
