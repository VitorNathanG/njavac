public class TraceStringAppendStore {
    static String log(String value) {
        System.out.println(value);
        return value;
    }

    public static void main(String[] args) {
        CharSequence[] texts = new CharSequence[1];
        texts[0] += log("a");
        System.out.println(texts[0]);
        texts = new StringBuilder[1];
        texts[0]
            += log("b");
        System.out.println("unreachable");
    }
}
