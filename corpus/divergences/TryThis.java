public class TryThis implements AutoCloseable {
    public void close() {
        System.out.println("closed");
    }

    void run() {
        try (this) { // error: NJP0001
            System.out.println("block");
        }
    }

    public static void main(String[] args) {
        new TryThis().run();
    }
}
