package sized;

import java.util.ArrayList;
import java.util.Collection;
import java.util.List;

/** Values in a collection of any type. */
public class Batch<C extends Collection<?>> {
    public C values;

    public static Batch<? extends ArrayList<String>> texts() {
        Batch<ArrayList<String>> batch = new Batch<>();
        batch.values = new ArrayList<>(List.of("a", "bcd"));
        return batch;
    }
}
