public class FinallyFieldUnassigned {
    final int value;

    FinallyFieldUnassigned(int argument) {
        try {
            if (argument > 0) {
                return; // error: NJS0001
            }
        } finally {
            argument++;
        }
        value = argument;
    }

    public static void main(String[] args) {
        new FinallyFieldUnassigned(1);
    }
}
