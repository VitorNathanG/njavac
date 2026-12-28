package inherit;

import java.util.List;

public class Source<S> {
    public static final Source<List<String>> TEXTS = new Source<>();
    public static final Source<List<Integer>> INTEGERS = new Source<>();
    public static final Source<Number> NUMBERS = new Source<>();

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Lists.Both<? super S> lists() {
        return new Lists.Texts();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Numbers.Both<? super S> numbers() {
        return new Numbers.One();
    }
}
