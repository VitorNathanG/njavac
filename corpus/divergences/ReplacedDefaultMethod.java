public class ReplacedDefaultMethod {
    interface Base {
        default String m(String... texts) { return "Base"; }
        default String m(Object... objects) { return "Object"; }
    }
    interface Fixed extends Base {
        default String m(String[] texts) { return "Fixed"; }
    }
    static class Middle implements Fixed {}
    static class Below extends Middle implements Base {}

    public static void main(String[] args) {
        // Fixed.m has the signature of the first method of Base, but no variable arity.
        System.out.println(new Below().m("x", "y"));
    }
}
