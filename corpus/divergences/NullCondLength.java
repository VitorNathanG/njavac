public class NullCondLength {
    static int length(int[] array) {
        return (true ? null : array).length; // javac: crash
    }

    public static void main(String[] args) {
        try {
            System.out.println(length(new int[2]));
        } catch (NullPointerException e) {
            System.out.println("null");
        }
    }
}
