public class AnonymousInitializer {
    static int fail() throws Exception {
        throw new Exception();
    }

    public static void main(String[] args) {
        System.out.println(new Object() { int value = fail(); }.value); // error: NJS0001
    }
}
