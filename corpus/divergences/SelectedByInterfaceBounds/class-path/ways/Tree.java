package ways;

public class Tree<T extends Cell<T>> {
    private final T top;

    private Tree(T top) {
        this.top = top;
    }

    public static Tree<? extends Leaf> ofLeaf() {
        return new Tree<Leaf>(new Leaf() { });
    }

    public T top() {
        return top;
    }

    public static String over(Pack<Leaf> pack) {
        return "Pack<Leaf>";
    }

    public static String over(Object value) {
        return "Object";
    }
}
