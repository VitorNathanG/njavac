public class CapturedDeadAssignment {
    public static void main(String[] args) {
        int count = 1;
        if (false) {
            count = 2;
        }
        class Local {
            int read() {
                return count; // error: NJS0001
            }
        }
        System.out.println(new Local().read());
    }
}
