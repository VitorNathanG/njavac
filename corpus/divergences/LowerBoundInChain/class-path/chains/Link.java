package chains;

import java.util.ArrayList;
import java.util.List;

public class Link<A extends Number, B extends A> {
    public Slot<A> slot = new Slot<>();

    @SuppressWarnings("unchecked")
    public Link() {
        slot.items = (A[]) new Number[1];
    }

    public List<A> list() {
        return new ArrayList<>();
    }
}
