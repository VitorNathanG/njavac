public class SignAfterReferenceCast {
    public static void main(String[] args) {
        Object value = (Comparable<Integer>) -5; // error: NJP0001
        System.out.println(value);
    }
}
