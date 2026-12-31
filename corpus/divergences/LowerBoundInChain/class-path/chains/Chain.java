package chains;

import java.util.List;

public class Chain<A extends Number, S> {
    @SuppressWarnings({"unchecked", "rawtypes"})
    public Link<A, ? super S> low = new Link();
    public Link<A, ?> open = low;
    public Slot<A> slot = low.slot;

    public Link<A, ? super S> low() {
        return low;
    }

    public static Chain<? extends Number, Integer> integers() {
        return new Chain<Number, Integer>();
    }

    public static List<Integer> list() {
        return List.of(5);
    }

    public static void take(List<? super Integer> list) {
        System.out.println("take(List)");
    }

    public static void take(Object object) {
        System.out.println("take(Object)");
    }
}
