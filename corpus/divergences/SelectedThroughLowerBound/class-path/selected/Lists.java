package selected;

import java.util.List;

public class Lists<T extends List<Integer>> {
    public void over(List<Integer> item) {
        System.out.println("List<Integer>");
    }

    public void over(Object item) {
        System.out.println("Object");
    }
}
