package capture;

import java.util.ArrayList;
import java.util.List;

public class Shelf {
    public static List<? super Integer> consumer() {
        return new ArrayList<Number>();
    }

    public static List<? extends Number> producer() {
        return new ArrayList<Integer>();
    }
}
