public class TraceInitializerBlock {
    static int zero;
    int first = 1;

    {
        int second = first + 1;
        if (second > 1) {
            first =
                second
                    / zero;
        }
    }

    TraceInitializerBlock(int value) {
        first = value;
    }

    TraceInitializerBlock() {
        this
            (zero > 0
                ? 3
                : 4);
    }

    public static void main(String[] args) {
        new TraceInitializerBlock();
    }
}
