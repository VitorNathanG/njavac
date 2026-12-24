public class TraceThrowCreation {
    TraceThrowCreation(int value) throws Exception {
        if (value == 1) {
            throw
                new Exception(
                    "value " + value);
        }
    }

    public static void main(String[] args)
            throws Exception {
        new TraceThrowCreation(0);
        new TraceThrowCreation(
            1);
    }
}
