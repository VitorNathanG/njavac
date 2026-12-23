public class TraceNullConstantField {
    final int size = 3;
    TraceNullConstantField next;

    public static void main(String[] args) {
        TraceNullConstantField head = new TraceNullConstantField();
        int total = head.size
            + head
                .next
                .size;
        System.out.println(total);
    }
}
