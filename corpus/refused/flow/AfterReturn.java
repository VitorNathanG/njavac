public class AfterReturn {
    public static void main(String[] args) {
        return;
        System.out.println(); // error: NJS0001
    }
}
