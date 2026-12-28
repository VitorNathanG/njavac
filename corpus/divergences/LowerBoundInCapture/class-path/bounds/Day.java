package bounds;

import java.util.function.Supplier;

public class Day implements Comparable<Day>, Supplier<Day> {
    public int compareTo(Day other) {
        return 0;
    }

    public Day get() {
        return this;
    }
}
