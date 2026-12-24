public class TryOuterThis implements AutoCloseable {
    public void close() {
        System.out.println("closed");
    }

    class Inner {
        void run() {
            try (TryOuterThis.this) { // error: NJP0001
                System.out.println("block");
            }
        }
    }

    public static void main(String[] args) {
        new TryOuterThis().new Inner().run();
    }
}
