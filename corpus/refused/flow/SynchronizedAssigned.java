public class SynchronizedAssigned {
    public static void main(String[] args) {
        final int value;
        synchronized (args) {
            value = 1;
        }
        value = 2; // error: NJS0001
    }
}
