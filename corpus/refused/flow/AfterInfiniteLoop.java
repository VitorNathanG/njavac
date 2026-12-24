public class AfterInfiniteLoop {
    public static void main(String[] args) {
        while (true) {
        }
        System.out.println(); // error: NJS0001
    }
}
