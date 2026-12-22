public class StringSwitchDefaultOnlyNull {
    public static void main(String[] args) {
        String s = null;
        switch (s) {
            default:
                System.out.println("bad");
                break;
        }
    }
}
