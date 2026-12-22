public class TraceNullFieldChain {
    TraceNullFieldChain next;
    int v;

    static TraceNullFieldChain make() {
        return new TraceNullFieldChain();
    }

    public static void main(String[] args) {
        TraceNullFieldChain t = make();
        t.next = make();
        int a = t
            .next
            .next
            .v;
    }
}
