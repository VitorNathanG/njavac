public class ProtectedStaticInitialization extends l.Base {
    static {
        System.out.println("initialized");
    }

    static class Nested {
        static int count() {
            return count; // error: NJS1001
        }
    }

    public static void main(String[] args) {
        System.out.println(Nested.count());
    }
}
