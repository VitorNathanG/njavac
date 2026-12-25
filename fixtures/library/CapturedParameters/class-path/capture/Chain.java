package capture;

public class Chain<A, B extends A, C extends B> {
    public String pick(A first, Object second) {
        return "A";
    }

    public String pick(C first, String second) {
        return "C";
    }
}
