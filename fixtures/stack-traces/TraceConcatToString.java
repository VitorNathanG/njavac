public class TraceConcatToString {
    int zero;

    public String toString() {
        return "v" +
            1 / zero;
    }

    static String pair(Object a, Object b) {
        return "x" +
            a +
            b;
    }

    public static void main(String[] args) {
        System.out.println(pair("a",
            new TraceConcatToString()));
    }
}
