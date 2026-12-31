package bounds;

/** A node whose subclasses name themselves as the type argument. */
public class Node<T extends Node<T>> {
    public T next;

    public T next() {
        return next;
    }

    public String name() {
        return "node";
    }

    public static class Leaf extends Node<Leaf> {
        public int size = 7;

        @Override
        public String name() {
            return "leaf";
        }

        public int twice() {
            return size * 2;
        }
    }

    public static Node<? extends Leaf> leaves() {
        Node<Leaf> node = new Node<>();
        node.next = new Leaf();
        node.next.next = new Leaf();
        node.next.next.size = 9;
        return node;
    }
}
