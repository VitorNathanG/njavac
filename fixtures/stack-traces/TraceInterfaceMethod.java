public class TraceInterfaceMethod
    implements Divider {
    public String divide(int value) {
        return Divider
            .super
            .divide(value);
    }

    public static void main(String[] args) {
        Splitter splitter = new Halves();
        System.out.println(new TraceInterfaceMethod().divide(5));
        System.out.println(splitter
            .divide(0));
    }
}

interface Splitter {
    Object divide(int value);
}

interface Halving extends Divider {
    default String divide(int value) {
        return "half "
            + Divider.super
                .divide(value);
    }
}

class Halves implements Halving {}

interface Divider
    extends Splitter {
    default String divide(int value) {
        return "" + this
            .inner(value);
    }

    private int inner(int value) {
        return Divider
            .quotient(value);
    }

    static int quotient(int value) {
        return 10
            / value;
    }
}
