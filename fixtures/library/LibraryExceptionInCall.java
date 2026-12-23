public class LibraryExceptionInCall {
    static String text() {
        System.out.println("text");
        return "12x";
    }

    static int parse() {
        return 1 + Integer.parseInt(text());
    }

    public static void main(String[] args) {
        System.out.println("before");
        System.out.println(parse());
    }
}
