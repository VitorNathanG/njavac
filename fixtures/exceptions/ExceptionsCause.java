public class ExceptionsCause {
    static Exception wrap(Throwable cause) {
        return new Exception("outer", cause);
    }

    public static void main(String[] args) throws Exception {
        throw wrap(new RuntimeException("middle", new Error("inner")));
    }
}
