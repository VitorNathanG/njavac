public class AnonymousStaticInitializer {
    static class Checked extends Exception {
    }

    static int fail() throws Checked {
        throw new Checked();
    }

    static void create() {
        new Object() {
            static int value = fail(); // javac: error
        };
    }

    public static void main(String[] args) {
        try {
            create();
        } catch (ExceptionInInitializerError e) {
            System.out.println(e.getCause() instanceof Checked);
        }
    }
}
