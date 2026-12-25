package capture;

public class Chooser<T> {
    public static Chooser<? super Integer> of() {
        return new Chooser<Number>();
    }

    public String pick(T item) {
        return "T";
    }

    public String pick(Integer item) {
        return "Integer";
    }
}
