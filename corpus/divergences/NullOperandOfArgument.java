public class NullOperandOfArgument {
    static String select(int i) {
        return "int";
    }

    static String select(Integer i) {
        return "Integer";
    }

    public static void main(String[] args) {
        int n = args.length;
        System.out.println(select(n == 0 ? 1 : n == 1 ? null : (Integer) 1));
    }
}
