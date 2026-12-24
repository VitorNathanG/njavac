public class SpecificFixedPart {
    static String m(int first, Object... rest) {
        return "int, Object...";
    }

    static String m(int... all) {
        return "int...";
    }

    public static void main(String[] args) {
        System.out.println(m(1)); // javac: error
    }
}
