public class TraceInstanceCall {
    TraceInstanceCall next;
    int v = 1;

    TraceInstanceCall step(int d) {
        v = 10
            / d;
        return this;
    }

    public static void main(String[] args) {
        TraceInstanceCall t = new TraceInstanceCall();
        t.step(1)
            .step(2)
            .step(
                t.v - 5);
    }
}
