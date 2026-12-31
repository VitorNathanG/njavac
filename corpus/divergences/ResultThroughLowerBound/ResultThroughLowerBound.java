import inherit.Source;

public class ResultThroughLowerBound {
    public static void main(String[] args) {
        // `List<String>` is a subtype of the raw `ArrayList` here, but not the other way round.
        System.out.println(Source.TEXTS.lists().list().get(0).length()); // javac: error
        // `List<String>` is not below the lower bound `List<Integer>`, so the raw type is preferred.
        Source.INTEGERS.lists().list().ensureCapacity(2);
        System.out.println(Source.INTEGERS.lists().list().get(0));
        // `Number` and `Integer` are subtypes of each other, and both are permitted.
        System.out.println(Source.NUMBERS.numbers().number().compareTo(1));
    }
}
