public class TraceFailedCast {
    static Object value() {
        return "text";
    }

    public static void main(String[] args) {
        int length = 1
            + ((int[])
                value()
              ).length;
        System.out.println(length);
    }
}
