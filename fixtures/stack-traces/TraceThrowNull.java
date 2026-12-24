public class TraceThrowNull {
    static RuntimeException none() {
        return null;
    }

    static void run() {
        throw
            none();
    }

    public static void main(String[] args) {
        run();
    }
}
