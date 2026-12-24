public class InstanceofPattern {
    public static void main(String[] args) {
        Object o = args;
        if (o instanceof String s) { // error: NJP1001
        }
    }
}
