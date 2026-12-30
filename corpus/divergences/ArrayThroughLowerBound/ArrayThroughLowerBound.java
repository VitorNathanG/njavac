import arrays.Source;

public class ArrayThroughLowerBound {
    public static void main(String[] args) {
        boolean isEmpty = args.length == 0;
        // Each array of references has a length and elements.
        System.out.println(Source.TEXT.num().items.length);
        System.out.println("get " + Source.TEXT.num().items[0]);
        for (Object item : isEmpty ? Source.TEXT.num().items : null) {
            System.out.println("each " + item);
        }
        System.out.println("cast " + ((Number[]) Source.TEXT.num().items)[0]);
        Source.TEXT.num().items[0] = "other";
        System.out.println("set " + Source.TEXT.num().items[0]);
        // The array is an `Object[]`, and its element is an `Integer`.
        Source.FIVE.whole().items[0]++;
        for (int item : Source.FIVE.whole().items) {
            System.out.println("whole " + item);
        }
        // This use needs the class of the bound.
        try {
            Number number = Source.TEXT.num().items[0];
            System.out.println(number);
        } catch (ClassCastException e) {
            System.out.println("no number");
        }
    }
}
