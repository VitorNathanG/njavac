public class TraceThrow {
    static RuntimeException make(String message) {
        return new RuntimeException(
            message
        );
    }

    static void run(int value) {
        if (value > 0)
            throw
                make(
                    "made"
                );
    }

    public static void main(String[] args) {
        run(0);
        run(1);
    }
}
