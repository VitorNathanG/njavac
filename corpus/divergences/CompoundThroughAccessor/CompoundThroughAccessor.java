public class CompoundThroughAccessor extends l.Counter {
    class Inner {
        int add() {
            return count += (count = 10);
        }
    }

    static class Nested {
        static int operand() {
            System.out.println("operand");
            return 1;
        }

        static void add(CompoundThroughAccessor object) {
            object.count += operand();
        }
    }

    public static void main(String[] args) {
        System.out.println(new CompoundThroughAccessor().new Inner().add());
        try {
            Nested.add(null);
        } catch (NullPointerException e) {
            System.out.println("no object");
        }
    }
}
