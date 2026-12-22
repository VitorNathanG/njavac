public class StringSwitchFoldedNull {
    public static void main(String[] args) {
        switch (false ? "a" : null) {
            case "a":
                System.out.println("a");
                break;
        }
    }
}
