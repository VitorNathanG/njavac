public class TraceArrayAfterCall {
    static int index(int i) {
        return i;
    }

    public static void main(String[] args) {
        int[] a = {1, 2};
        int x = a[0] +
            index(1) +
            a[2];
        System.out.println(x);
    }
}
