public class AccessorOfHidingClass extends l.Base {
    static class Hiding extends l.Base {
        static int value;

        static class Nested {
            static int read() {
                return AccessorOfHidingClass.value;
            }
        }
    }

    public static void main(String[] args) {
        System.out.println(Hiding.Nested.read());
    }
}
