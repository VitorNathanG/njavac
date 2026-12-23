public class TraceConstructorCallArgument {
    static int[] values = {1, 2};

    TraceConstructorCallArgument(int first, int second) {
    }

    TraceConstructorCallArgument(int index) {
        this(
            index > 1 ? 1 : 2,
            pick(
                index));
    }

    static int pick(int index) {
        return values[index];
    }

    public static void main(String[] args) {
        new TraceConstructorCallArgument(1);
        new TraceConstructorCallArgument(5);
    }
}
