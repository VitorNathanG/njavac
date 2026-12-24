public class CatchParameterTwice {
    public static void main(String[] args) {
        try {
            System.out.println();
        } catch (RuntimeException args) { // error: NJS0001
        }
    }
}
