package access;

public class Root {
    public static Root root = new Root(1, new Root(2, new Root(3, null)));
    public int value;
    public final Root child;

    Root(int value, Root child) {
        this.value = value;
        this.child = child;
    }
}
