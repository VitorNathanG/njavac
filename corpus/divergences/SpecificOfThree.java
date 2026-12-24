public class SpecificOfThree {
    static String m(int first, Object... rest) {
        return "int, Object...";
    }

    static String m(int... all) {
        return "int...";
    }

    static String m(long first, long... rest) {
        return "long, long...";
    }

    public static void main(String[] args) {
        System.out.println(m(1)); // javac: error
    }
}
