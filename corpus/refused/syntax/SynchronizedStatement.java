public class SynchronizedStatement {
    public static void main(String[] args) {
        synchronized (args) return; // error: NJP0001
    }
}
