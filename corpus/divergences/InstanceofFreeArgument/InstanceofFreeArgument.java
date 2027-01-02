import sources.Entry;
import sources.Holder;

public class InstanceofFreeArgument {
    static boolean isHolder(Entry<Integer, String> entry) {
        Holder<Integer, String> holder = null;
        // An object can be an `Entry<Integer, String>` and a `Holder<Integer, Long>`.
        return entry instanceof Holder<Integer, String>; // error: NJS0001
    }
}
