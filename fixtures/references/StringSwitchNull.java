public class StringSwitchNull {
    public static void main(String[] args) {
        String s = null;
        switch (s) {
            case "a":
                System.out.println("a");
                break;
            default:
                System.out.println("default");
                break;
        }
    }
}
