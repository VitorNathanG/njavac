public class AfterBreak {
    public static void main(String[] args) {
        while (args.length == 0) {
            break;
            System.out.println(); // error: NJS0001
        }
    }
}
