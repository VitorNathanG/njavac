package members;

public class Counter {
    public static int total = 40;
    public static int count = -1;
    public static int[] history = {1, 2, 3};
    public static Counter last;
    public int value = total;
    static int hidden = 3;

    public Counter next() {
        total += hidden;
        return new Counter();
    }

    public static int add(int a, int b) {
        return a + b;
    }

    public static long add(long a, long b) {
        return a * b;
    }
}
