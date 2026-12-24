public class Ambiguous {
    public static void main(String[] args) {
        run(null); // error: NJS0001
    }

    static void run(String s) {
    }

    static void run(Thread t) {
    }
}
