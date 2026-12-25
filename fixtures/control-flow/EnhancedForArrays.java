import java.io.Serializable;

public class EnhancedForArrays {
    int[] a = {7, 8};
    int x = 9;

    static int[] numbers() {
        System.out.println("numbers");
        return new int[] {1, 2, 3};
    }

    static int sum(int[] values) {
        int sum = 0;
        for (int value : values) sum += value;
        return sum;
    }

    // The variable is not in scope in the expression.
    void fields() {
        for (int a : a) System.out.println(a);
        for (final int x : new int[] {x, this.x + 1}) System.out.println(x);
    }

    // A loop without a body still evaluates and converts.
    static void empty(int[] values, Integer[] boxes) {
        try {
            for (int value : values) ;
            System.out.println("no exception for the array");
        } catch (NullPointerException e) {
            System.out.println("null array");
        }
        try {
            for (int value : boxes) { }
            System.out.println("no exception for the elements");
        } catch (NullPointerException e) {
            System.out.println("null element");
        }
    }

    static void conversions(byte[] bytes, char[] chars, Integer[] boxes, int[] ints) {
        for (long value : bytes) System.out.println(value);
        for (int value : chars) System.out.println(value);
        for (int value : boxes) System.out.println(value);
        for (double value : boxes) System.out.println(value);
        for (Number value : boxes) System.out.println(value.longValue());
        for (Integer value : ints) System.out.println(value.byteValue());
        for (Object value : ints) System.out.println(value);
        for (Comparable value : ints) System.out.println(value);
        for (boolean value : new boolean[] {true, false}) System.out.println(value);
        for (float value : new long[] {1L << 40, -1}) System.out.println(value);
        for (int value[] : new int[][] {{1}, {2, 3}}) System.out.println(value.length);
        for (Object value : new int[2][1]) System.out.println(value instanceof int[]);
    }

    static void bounds(boolean first) {
        for (Serializable value : first ? new Integer[] {1} : new String[] {"text"}) {
            System.out.println(value);
        }
        for (Object value : first ? null : new String[] {"other"}) System.out.println(value);
    }

    static void changes() {
        int[] values = numbers();
        for (int value : values) {
            values[2] = 30;
            value++;
            System.out.println(value);
        }
        for (int value : values) {
            values = null;
            System.out.println(value);
        }
    }

    static void jumps(int[][] rows) {
        outer:
        for (int[] row : rows) {
            for (int value : row) {
                if (value == 2) continue outer;
                if (value == 5) break outer;
                if (value == 4) break;
                System.out.println(value);
            }
            System.out.println("end of row");
        }
        for (int value : numbers()) {
            switch (value) {
                case 1:
                    continue;
                case 2:
                    break;
                default:
                    System.out.println("switch " + value);
            }
        }
        for (int value : numbers()) {
            try {
                if (value == 2) continue;
                if (value == 3) break;
                System.out.println("try " + value);
            } finally {
                for (char c : new char[] {'a', 'b'}) System.out.println("finally " + value + c);
            }
        }
    }

    static void captures() {
        Object[] objects = new Object[3];
        int count = 0;
        for (int value : numbers()) {
            objects[count++] = new Object() {
                public String toString() {
                    return "captured " + value;
                }
            };
        }
        for (final Object object : objects) System.out.println(object);
    }

    static int assigned(int[] values) {
        final int last;
        int found;
        for (int value : values) {
            last = value;
            found = last;
            return found;
        }
        found = -1;
        return found;
    }

    static void slots(long[] longs, double[] doubles) {
        for (long value : longs) {
            long twice = value * 2;
            System.out.println(twice);
        }
        int sum = 4;
        for (double value : doubles) {
            for (long inner : longs) sum += (int) (value * inner);
        }
        System.out.println(sum);
    }

    public static void main(String[] args) {
        for (String arg : args) System.out.println(arg);
        System.out.println(sum(numbers()));
        System.out.println(sum(new int[0]));
        new EnhancedForArrays().fields();
        empty(numbers(), new Integer[] {1});
        empty(null, new Integer[] {1, null});
        conversions(new byte[] {1, -1}, new char[] {'a'}, new Integer[] {3}, new int[] {4});
        bounds(true);
        try {
            bounds(false);
        } catch (NullPointerException e) {
            System.out.println("null operand");
        }
        changes();
        jumps(new int[][] {{1, 2, 3}, {3, 4}, {6}, {5, 6}, {7}});
        captures();
        System.out.println(assigned(numbers()));
        System.out.println(assigned(new int[0]));
        slots(new long[] {1, 2}, new double[] {0.5, 3});
    }
}
