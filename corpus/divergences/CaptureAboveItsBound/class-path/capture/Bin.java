package capture;

import java.util.ArrayList;
import java.util.List;

public class Bin<T extends Number> {
    public static Bin<? super Number> of() {
        return new Bin<Number>();
    }

    public List<T> items() {
        return new ArrayList<T>();
    }

    public String put(List<T> items) {
        return "List";
    }

    public String put(Object items) {
        return "Object";
    }
}
