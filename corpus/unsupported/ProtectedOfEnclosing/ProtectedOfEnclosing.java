public class ProtectedOfEnclosing extends p.A {
    static class Nested {
        int count() {
            return count; // error: NJS1001
        }
    }

    public static void main(String[] args) {
        System.out.println(new Nested().count());
    }
}
