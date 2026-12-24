public class SynchronizedNull {
    public static void main(String[] args) {
        synchronized (null) { // error: NJS0001
        }
    }
}
