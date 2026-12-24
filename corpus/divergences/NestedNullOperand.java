public class NestedNullOperand {
    static Integer pick(int n) {
        return n == 0 ? 1 : n == 1 ? null : (Integer) 3;
    }

    public static void main(String[] args) {
        System.out.println(pick(0));
        System.out.println(pick(1));
    }
}
