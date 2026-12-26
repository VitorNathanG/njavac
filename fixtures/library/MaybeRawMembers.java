import java.util.*;

/** Members of values that can have a raw type, for which only the result has type arguments. */
public class MaybeRawMembers {
    static void keys(boolean isRaw) {
        HashMap map = new HashMap();
        map.put("a", 1);
        Properties properties = new Properties();
        System.out.println((isRaw ? map : properties).keySet());
    }

    static void order(boolean isRaw) {
        TreeSet set = new TreeSet();
        System.out.println((isRaw ? set.spliterator() : "a".lines().spliterator()).getComparator());
    }

    public static void main(String[] args) {
        keys(true);
        keys(false);
        order(true);
    }
}
