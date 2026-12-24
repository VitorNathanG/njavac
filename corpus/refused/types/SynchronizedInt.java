public class SynchronizedInt {
    public static void main(String[] args) {
        synchronized (args.length) { // error: NJS0001
        }
    }
}
