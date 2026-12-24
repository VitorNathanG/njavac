public class CatchUnassigned {
    public static void main(String[] args) {
        int value;
        try {
            value = Integer.parseInt("1");
        } catch (NumberFormatException e) {
        }
        System.out.println(value); // error: NJS0001
    }
}
