package members;

public class Names {
    public static final int BASE = 10;

    public static String join(String a, String b) {
        return a + "-" + b;
    }

    public static String join(String a, char b) {
        return a + "+" + b;
    }

    public static String join(String a) {
        return a + ".";
    }
}
