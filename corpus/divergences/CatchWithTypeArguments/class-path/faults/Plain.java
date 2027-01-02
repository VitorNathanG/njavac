package faults;

public class Plain {
    public class Fault extends Exception {
    }

    public static class Sub<X> extends Plain {
    }
}
