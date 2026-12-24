public class CapturedAssignedLater {
    public static void main(String[] args) {
        int count = args.length;
        class Local {
            int read() {
                return count; // error: NJS0001
            }
        }
        count++;
        System.out.println(new Local().read());
    }
}
