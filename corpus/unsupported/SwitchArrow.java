public class SwitchArrow {
    public static void main(String[] args) {
        switch (args.length) {
            case 0 -> { // error: NJP1001
            }
            default -> {
            }
        }
    }
}
