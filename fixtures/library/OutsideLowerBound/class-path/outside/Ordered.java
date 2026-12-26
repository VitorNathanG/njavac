package outside;

public class Ordered<T extends Comparable<? super T>> {
    public void order(Comparable<Integer> item) {
        System.out.println("integers " + item);
    }

    public void order(Object item) {
        System.out.println("any " + item);
    }
}
