public class UnboxedNullOperand {
    public static void main(String[] args) {
        Integer i = 1;
        int x = args.length == 0 ? i : null; // error: NJS0001
        System.out.println(x);
    }
}
