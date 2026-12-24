package p;

public class A {
    Object m() {
        return "A";
    }

    public static Object call(A a) {
        return a.m();
    }
}
