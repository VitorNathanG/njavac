package p;

public class A {
    String m() {
        return "A";
    }

    public static String call(q.X x) {
        return x.m(); // error: NJS1001
    }
}
