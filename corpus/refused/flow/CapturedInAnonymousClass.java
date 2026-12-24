public class CapturedInAnonymousClass {
    public static void main(String[] args) {
        int count = args.length;
        count++;
        System.out.println(new Object() {
            int read() {
                return count; // error: NJS0001
            }
        }.read());
    }
}
