import results.Net;

/** Neither `List<Node>` nor the list of the type variable is a subtype of the other. */
public class ResultOfInterfaceBounds {
    static void call() {
        Net.ofNode().first().peers(); // error: NJS0001
    }
}
