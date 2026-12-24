public class CatchNeverThrown {
    public static void main(String[] args) {
        try {
            System.out.println();
        } catch (java.io.IOException e) { // error: NJS0001
        }
    }
}
