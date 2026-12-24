public class CapturedUnassigned {
    public static void main(String[] args) {
        int count;
        class Local {
            int read() {
                return count; // error: NJS0001
            }
        }
        count = 1;
        System.out.println(new Local().read());
    }
}
