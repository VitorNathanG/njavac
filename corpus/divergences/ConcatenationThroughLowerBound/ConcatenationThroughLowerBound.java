import text.Source;

public class ConcatenationThroughLowerBound {
    public static void main(String[] args) {
        boolean isEmpty = args.length == 0;
        System.out.println("get " + Source.TEXT.num().get());
        // An object of each class has a text, so the value is not cast to `Number`.
        System.out.println("one " + (isEmpty ? Source.TEXT.num().get() : null));
        System.out.println("nested " + (isEmpty ? (isEmpty ? Source.TEXT.num().get() : null) : null));
        System.out.println("cast " + (Number) Source.TEXT.num().get());
        String text = "assigned ";
        text += isEmpty ? Source.TEXT.num().get() : null;
        System.out.println(text);
        // The type has the class `String`, and the object is an `Integer`.
        System.out.println("word " + Source.FIVE.word().get());
        text = "chosen ";
        text += isEmpty ? Source.FIVE.word().get() : null;
        System.out.println(text);
    }
}
