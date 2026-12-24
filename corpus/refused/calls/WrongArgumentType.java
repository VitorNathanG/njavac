public class WrongArgumentType {
    public static void main(String[] args) {
        run("a"); // error: NJS0001
    }

    static void run(int x) {
    }
}
