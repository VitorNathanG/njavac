import inherit.Source;
import java.util.ArrayList;
import java.util.List;

public class ResultThroughLowerBound {
    static String kind(ArrayList list) {
        return "ArrayList";
    }

    static String kind(List list) {
        return "List";
    }

    static String kind(Number number) {
        return "Number";
    }

    static String kind(Integer number) {
        return "Integer";
    }

    public static void main(String[] args) {
        // `List<String>` is a subtype of the raw `ArrayList` here, but not the other way round.
        System.out.println(kind(Source.TEXTS.lists().list()));
        System.out.println(Source.TEXTS.lists().list().get(0));
        // `List<String>` is not below the lower bound `List<Integer>`, so the raw type is preferred.
        System.out.println(kind(Source.INTEGERS.lists().list()));
        // `Number` and `Integer` are subtypes of each other, and both are permitted.
        System.out.println(kind(Source.NUMBERS.numbers().number()));
    }
}
