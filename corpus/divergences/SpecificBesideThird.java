public class SpecificBesideThird {
    static String m(int... all) {
        return "int...";
    }

    static String m(int first, double... rest) {
        return "int, double...";
    }

    static String m(long first, long... rest) {
        return "long, long...";
    }

    public static void main(String[] args) {
        System.out.println(m(1)); // error: NJS0001
    }
}
