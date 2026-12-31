package withinclass;

public class Sink<T extends Number> {
    public static int total;

    public void put(int value) {
        total += value;
    }

    public static Sink<? super Integer> ofInts() {
        return new Sink<Number>();
    }
}
