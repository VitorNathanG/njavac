public class SpecificBothWays {
    static String m(int first, long... rest) {
        return "int, long...";
    }

    static String m(int... all) {
        return "int...";
    }

    public static void main(String[] args) {
        System.out.println(m(1)); // error: NJS0001
    }
}
