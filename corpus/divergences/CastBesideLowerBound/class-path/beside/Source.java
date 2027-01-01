package beside;

import java.util.List;

@SuppressWarnings({"unchecked", "rawtypes"})
public class Source {
    public static Comparable<? super Number> aboveNumber() {
        return (Comparable) 5;
    }

    public static Box<? extends List<Integer>> lists() {
        return (Box) new TextLists();
    }
}
