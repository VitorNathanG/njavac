public class TraceEnhancedFor {
    int[] values;

    TraceEnhancedFor(int[] values) {
        this.values = values;
    }

    TraceEnhancedFor self() {
        return this;
    }

    int[] get(int unused) {
        return values;
    }

    void nullArray() {
        for (int value :
                self()
                    .get(
                        1))
            System.out.println(value);
    }

    static void nullElement(Integer[] boxes) {
        for (long value
                :
                boxes) {
            System.out.println(value);
        }
    }

    static void inExpression(int[][] rows) {
        for (int value :
                rows
                    [
                        2]) {
            System.out.println(value);
        }
    }

    static void inBody(int[] divisors) {
        for (int divisor :
                divisors)
            System.out.println(
                6
                    / divisor);
    }

    public static void main(String[] args) {
        for (int i = 0; i < 4; i++) {
            try {
                switch (i) {
                    case 0 -> new TraceEnhancedFor(null).nullArray();
                    case 1 -> nullElement(new Integer[] {1, null});
                    case 2 -> inExpression(new int[1][1]);
                    default -> inBody(new int[] {2, 0});
                }
            } catch (RuntimeException e) {
                e.printStackTrace();
            }
        }
    }
}
