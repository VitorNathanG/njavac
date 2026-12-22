public class TraceImplicitConstructor {
    int[] a = new int[1];

    int b = a[fail(1)];

    int fail(int i) {
        return i;
    }

    public static void main(String[] args) {
        System.out.println(
            new TraceImplicitConstructor()
                .b);
    }
}
