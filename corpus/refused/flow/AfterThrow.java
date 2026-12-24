public class AfterThrow {
    public static void main(String[] args) {
        throw new RuntimeException();
        System.out.println(); // error: NJS0001
    }
}
