import called.Source;

public class CalledThroughLowerBound {
    public static void main(String[] args) {
        boolean isEmpty = args.length == 0;
        // `Object` declares each method, so the object need not be a `Number`.
        System.out.println(Source.TEXT.num().get().toString());
        System.out.println((isEmpty ? Source.TEXT.num().get() : null).equals("text"));
        System.out.println(((Number) Source.TEXT.num().get()).hashCode() == "text".hashCode());
        System.out.println(Source.TEXT.num().array().equals(null));
        // The object before a `static` member is discarded.
        System.out.println(Source.TEXT.whole().get().parseInt("7"));
        System.out.println(Source.TEXT.whole().get().MAX_VALUE);
    }
}
