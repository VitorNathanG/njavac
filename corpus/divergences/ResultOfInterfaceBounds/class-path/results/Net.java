package results;

public class Net<T extends Peer<T>> {
    public static Net<? extends Node> ofNode() {
        return new Net<Node>();
    }

    public T first() {
        return null;
    }
}
