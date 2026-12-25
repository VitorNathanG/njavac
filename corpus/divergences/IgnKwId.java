public class IgnKwId {
    static int i\u200Bf = 1; // javac: error

    public static void main(String[] args) {
        System.out.println(i\u200Bf);
    }
}
