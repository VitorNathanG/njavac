package bounds;

import java.util.List;

public class Source<S> {
    public static Source<String> text() {
        return new Source<>();
    }

    public static Lists<?, ? super List<Integer>> integerLists() {
        return new Lists<Integer, List<Integer>>();
    }

    public static List<Integer> integers() {
        return List.of(5);
    }

    public static Sorted<? super Day> days() {
        return new Sorted<Day>();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Lists<?, ? super S> lists() {
        return new Lists();
    }
}
