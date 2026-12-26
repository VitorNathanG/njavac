package selected;

import java.util.List;

public class Source<R, S> {
    public static Source<Integer, String> text() {
        return new Source<>();
    }

    public static Source<Integer, List<String>> strings() {
        return new Source<>();
    }

    public static Source<Integer, Comparable<Integer>> comparable() {
        return new Source<>();
    }

    public static Comparable<Integer> five() {
        return 5;
    }

    public static Comparable<Integer>[] fives() {
        return new Integer[] {5, 5};
    }

    public static List<String> words() {
        return List.of("a");
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Numbers<? super S> numbers() {
        return new Numbers();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public NumberOuter<? super S> outer() {
        return new NumberOuter();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Lists<? super S> lists() {
        return new Lists();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Tasks<? super R, ? super S> tasks() {
        return new Tasks();
    }
}
