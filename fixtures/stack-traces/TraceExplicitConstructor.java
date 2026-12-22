public class TraceExplicitConstructor {
    int a;

    TraceExplicitConstructor(
            int x,
            int y)
    {
        super
            ();
        a = x;
        a /=
            y;
    }

    static int zero() {
        return 0;
    }

    public static void main(String[] args) {
        TraceExplicitConstructor first =
            new TraceExplicitConstructor(
                1,
                1);
        new
            TraceExplicitConstructor(
                first.a,
                zero());
    }
}
