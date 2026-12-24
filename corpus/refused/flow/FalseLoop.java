public class FalseLoop {
    public static void main(String[] args) {
        while (false) { // error: NJS0001
            System.out.println();
        }
    }
}
