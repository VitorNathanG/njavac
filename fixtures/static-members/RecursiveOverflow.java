public class RecursiveOverflow {
    static int dive(int n) {
        return dive(n + 1);
    }

    public static void main(String[] args) {
        System.out.println(dive(0));
    }
}
