package capture;

import java.util.ArrayList;
import java.util.List;

public class Source {
    public static List<? super Integer> consumer() {
        return new ArrayList<Number>();
    }

    public static List<? extends Number> producer() {
        return new ArrayList<Integer>(List.of(7));
    }

    public static Sink<? super Integer> sink() {
        return new Sink<Object>();
    }

    public static Sink<? extends Number> closed() {
        return new Sink<Integer>();
    }

    public static Rows<? super Integer> rows() {
        return new Rows<Number>();
    }

    public static Numbers<? extends Comparable<?>> numbers() {
        return new Numbers<Integer>();
    }

    public static Numbers<? extends Integer> integers() {
        return new Numbers<Integer>();
    }

    public static Ordered<? super String> ordered() {
        return new Ordered<String>("a");
    }

    public static Constants<? super Thread.State> states() {
        return new Constants<Thread.State>();
    }

    public static Chain<?, ?, ?> chain() {
        return new Chain<Object, Number, Integer>();
    }
}
