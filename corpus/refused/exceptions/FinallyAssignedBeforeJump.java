public class FinallyAssignedBeforeJump {
    public static void main(String[] args) {
        final int value;
        while (true) {
            try {
                if (args.length == 0) {
                    break;
                }
            } finally {
                value = 1;
            }
            return;
        }
        value = 2; // error: NJS0001
    }
}
