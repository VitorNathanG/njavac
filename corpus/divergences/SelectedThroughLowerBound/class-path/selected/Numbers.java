package selected;

import java.util.List;

public class Numbers<T extends Number> {
    public void over(Number item) {
        System.out.println("Number");
    }

    public void over(Object item) {
        System.out.println("Object");
    }

    public void each(List<? extends Number> items) {
        System.out.println("List<? extends Number>");
    }

    public void each(Object item) {
        System.out.println("Object");
    }

    public void all(Number[] items) {
        System.out.println("Number[] " + items.length);
    }

    public void all(Object item) {
        System.out.println("Object");
    }

    public class Item {
        public Item(Number item) {
            System.out.println("Item " + item);
        }

        public Item(Object item) {
            System.out.println("Item of an object");
        }
    }
}
