public class TraceStringSwitchSelector {
    static String identity(String s) {
        return s;
    }

    public static void main(String[] args) {
        String s = null;
        switch (
            identity(
                s)) {
            case "a":
                System.out.println("a");
                break;
            default:
                System.out.println("other");
        }
    }
}
