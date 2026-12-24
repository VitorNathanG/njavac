public class AnonymousClass {
    public static void main(String[] args) {
        Runnable r = new Runnable() { public void run() {} }; // error: NJP1001
    }
}
